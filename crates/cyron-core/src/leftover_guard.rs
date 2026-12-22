//! What leftover cleanup may never touch.
//!
//! These checks run on the path Windows reports for an already opened file,
//! never on the text a scan or a request carried, and they run again inside
//! the elevated helper. The folders come from Windows itself rather than from
//! environment variables, because any program can change those for the user.

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winreg::enums::{HKEY_LOCAL_MACHINE, HKEY_USERS};
use winreg::RegKey;

use crate::cleanup::normalize_key;

/// The program whose leftovers are being removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemovedProgram {
    pub app_id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    /// Folders its uninstaller and icon were in. Weaker than the install
    /// location: they tie a folder to the program but never preselect it.
    pub folders: Vec<String>,
}

fn key(path: impl AsRef<Path>) -> String {
    normalize_key(path.as_ref())
}

fn inside(child: &str, parent: &str) -> bool {
    !parent.is_empty()
        && child.len() > parent.len()
        && child.starts_with(parent)
        && child.as_bytes()[parent.len()] == b'\\'
}

fn same_or_inside(child: &str, parent: &str) -> bool {
    child == parent || inside(child, parent)
}

/* ------------------------------------------------------------------ places */

/// Where Windows keeps things on this PC, as comparison keys.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// `c:`
    pub system_drive: String,
    pub windows: Vec<String>,
    pub program_files: Vec<String>,
    pub program_data: Vec<String>,
    /// The folder that holds every profile, `c:\users`.
    pub profiles: Vec<String>,
    /// Cyron's own folders.
    pub own: Vec<String>,
}

/// The real Windows folder, from the kernel rather than `%WINDIR%`.
pub fn windows_folder() -> PathBuf {
    let mut buffer = [0u16; 512];
    let length = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW(
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    } as usize;
    if length == 0 || length >= buffer.len() {
        return PathBuf::from(r"C:\Windows");
    }
    PathBuf::from(OsString::from_wide(&buffer[..length]))
}

fn machine_value(path: &str, name: &str) -> Option<String> {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(path)
        .ok()?
        .get_value::<String, _>(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// `C:\ProgramData` as the machine registry has it.
pub fn program_data_folder() -> PathBuf {
    let drive = windows_folder().to_string_lossy()[..2].to_string();
    let raw = machine_value(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList",
        "ProgramData",
    )
    .unwrap_or_else(|| r"%SystemDrive%\ProgramData".into());
    PathBuf::from(expand_drive(&raw, &drive))
}

fn expand_drive(raw: &str, drive: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    match lower.strip_prefix("%systemdrive%") {
        Some(rest) => format!("{drive}{}", &raw[raw.len() - rest.len()..]),
        None => raw.to_string(),
    }
}

impl Places {
    pub fn read() -> Self {
        let windows = windows_folder();
        let drive = windows.to_string_lossy()[..2].to_string();
        let mut places = Self {
            system_drive: drive.to_ascii_lowercase(),
            windows: vec![key(&windows)],
            program_files: vec![
                key(format!(r"{drive}\Program Files")),
                key(format!(r"{drive}\Program Files (x86)")),
            ],
            program_data: vec![key(program_data_folder())],
            profiles: vec![key(format!(r"{drive}\Users"))],
            own: vec![key(crate::leftover_store::store_folder())],
        };
        let current = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
        for name in ["ProgramFilesDir", "ProgramFilesDir (x86)", "ProgramW6432Dir"] {
            places
                .program_files
                .extend(machine_value(current, name).map(key));
        }
        if let Some(raw) = machine_value(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList",
            "ProfilesDirectory",
        ) {
            places.profiles.push(key(expand_drive(&raw, &drive)));
        }
        // Environment values only ever add protection; they never replace it.
        let add = |list: &mut Vec<String>, name: &str| {
            list.extend(
                std::env::var(name)
                    .ok()
                    .filter(|value| Path::new(value).is_absolute())
                    .map(key),
            )
        };
        add(&mut places.windows, "WINDIR");
        add(&mut places.program_files, "ProgramFiles");
        add(&mut places.program_files, "ProgramFiles(x86)");
        add(&mut places.program_data, "ProgramData");
        if let Some(parent) = std::env::var("USERPROFILE")
            .ok()
            .and_then(|profile| Path::new(&profile).parent().map(key))
            .filter(|parent| parent.contains('\\'))
        {
            places.profiles.push(parent);
        }
        if let Ok(exe) = std::env::current_exe() {
            places.own.push(key(&exe));
        }
        for list in [
            &mut places.windows,
            &mut places.program_files,
            &mut places.program_data,
            &mut places.profiles,
        ] {
            list.sort();
            list.dedup();
        }
        places
    }

    /// `c:\users\name` and what follows it, when `path` is in a profile.
    fn in_profile<'a>(&self, path: &'a str) -> Option<(&'a str, Vec<&'a str>)> {
        let base = self.profiles.iter().find(|base| inside(path, base))?;
        let rest = &path[base.len() + 1..];
        let mut parts = rest.split('\\');
        let user = parts.next()?;
        Some((&path[..base.len() + 1 + user.len()], parts.collect()))
    }

    fn holds_protected(&self, path: &str) -> bool {
        self.windows
            .iter()
            .chain(&self.program_files)
            .chain(&self.program_data)
            .chain(&self.profiles)
            .chain(&self.own)
            .any(|place| same_or_inside(place, path))
    }
}

/// Folders Windows owns directly under Program Files, ProgramData and AppData.
/// Anything starting with "windows" is refused as well.
const SYSTEM_NAMES: &[&str] = &[
    "common files",
    "internet explorer",
    "modifiablewindowsapps",
    "msbuild",
    "reference assemblies",
    "uninstall information",
    "dotnet",
    "package cache",
    "packages",
    "programs",
    "temp",
    "ssh",
    "usoshared",
    "usoprivate",
    "regid.1991-06.com.microsoft",
    "softwaredistribution",
    "application data",
    "applicationdata",
    "documents",
    "desktop",
    "start menu",
    "templates",
    "comms",
    "connecteddevicesplatform",
    "crashdumps",
    "d3dscache",
    "history",
    "temporary internet files",
    "virtualstore",
    "publishers",
    "placeholdertilelogofolder",
    "peerdistrepub",
    "system",
    "system32",
    "services",
    "speechengines",
    "dev.cyron.uninstaller",
];

/// Roots of a drive that belong to Windows.
const DRIVE_NAMES: &[&str] = &[
    "$recycle.bin",
    "$winreagent",
    "$windows.~bt",
    "$windows.~ws",
    "$sysreset",
    "system volume information",
    "recovery",
    "boot",
    "efi",
    "perflogs",
    "msocache",
    "config.msi",
    "windows.old",
    "documents and settings",
];

fn is_system_name(name: &str) -> bool {
    name.starts_with("windows")
        || matches!(
            name,
            "microsoft" | "microsoft shared" | "microsoft update health tools" | "microsoft security client"
        )
        || SYSTEM_NAMES.contains(&name)
        || crate::leftovers::SHARED_VENDORS.contains(&name)
}

const USER_FOLDERS: &[&str] = &[
    "desktop", "documents", "downloads", "music", "pictures", "videos", "onedrive", "contacts",
    "favorites", "links", "saved games", "searches", "3d objects", ".ssh",
];

/// Refuses every folder that isn't one program's own. `path` must be the
/// path Windows reports for the opened folder.
pub fn check_folder(path: &Path, places: &Places) -> Result<(), String> {
    let key = key(path);
    let refuse = |why: &str| Err(format!("{} {why}", path.display()));
    if !path.is_absolute() || key.starts_with("\\\\") {
        return refuse("isn't on a local drive.");
    }
    let parts: Vec<&str> = key.split('\\').collect();
    if parts.len() < 3 {
        return refuse("is at the top of a drive, so Cyron leaves it alone.");
    }
    if DRIVE_NAMES.contains(&parts[1]) || places.windows.iter().any(|w| same_or_inside(&key, w)) {
        return refuse("belongs to Windows.");
    }
    if places.holds_protected(&key) {
        return refuse("holds files that Windows or Cyron needs.");
    }
    if parts
        .iter()
        .any(|part| *part == "windowsapps" || *part == "dev.cyron.uninstaller")
        || places.own.iter().any(|own| same_or_inside(&key, own))
    {
        return refuse("is looked after by Windows or Cyron.");
    }
    for base in places.program_files.iter().chain(&places.program_data) {
        if !inside(&key, base) {
            continue;
        }
        let rest: Vec<&str> = key[base.len() + 1..].split('\\').collect();
        return check_program_place(path, &rest);
    }
    if let Some((_, rest)) = places.in_profile(&key) {
        return match rest.as_slice() {
            [] => refuse("is a whole user profile."),
            ["appdata"] | ["appdata", "local" | "locallow" | "roaming"] => {
                refuse("holds every program's data.")
            }
            ["appdata", _, inner @ ..] => check_program_place(path, inner),
            [first, ..] if USER_FOLDERS.contains(first) || first.starts_with("onedrive") => {
                refuse("is a personal folder.")
            }
            _ => Ok(()),
        };
    }
    Ok(())
}

/// Checks the names after Program Files, ProgramData or AppData\Local.
fn check_program_place(path: &Path, rest: &[&str]) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("{} {why}", path.display()));
    match rest {
        [] => refuse("holds every program."),
        // One level is a vendor or program folder.
        [only] if is_system_name(only) => refuse("is shared by Windows or several programs."),
        [_] => Ok(()),
        ["temp" | "programs", ..] => Ok(()),
        ["common files", inner @ ..] => match inner {
            [first, ..] if is_system_name(first) => refuse("is shared by several programs."),
            _ => Ok(()),
        },
        // Start menu groups live inside Microsoft\Windows.
        ["microsoft", "windows", "start menu", "programs", group @ ..] => match group {
            [name, ..]
                if !name.starts_with("windows")
                    && !matches!(
                        *name,
                        "startup" | "accessories" | "accessibility" | "administrative tools"
                            | "system tools" | "maintenance"
                    ) =>
            {
                Ok(())
            }
            _ => refuse("is part of the Start menu itself."),
        },
        [first, ..]
            if is_system_name(first)
                && (SYSTEM_NAMES.contains(first)
                    || !crate::leftovers::SHARED_VENDORS.contains(first)
                    || *first == "microsoft") =>
        {
            refuse("belongs to Windows.")
        }
        _ => Ok(()),
    }
}

/// Single files are only ever shortcuts on the Desktop or in the Start menu.
pub fn check_file(path: &Path, places: &Places) -> Result<(), String> {
    let key = key(path);
    let is_shortcut = key.ends_with(".lnk") || key.ends_with(".url") || key.ends_with(".appref-ms");
    let known_place = key.contains(r"\microsoft\windows\start menu\programs\")
        || places
            .in_profile(&key)
            .is_some_and(|(_, rest)| rest.first() == Some(&"desktop") && rest.len() == 2);
    let ours = places
        .program_data
        .iter()
        .any(|base| inside(&key, base))
        || places.in_profile(&key).is_some();
    if is_shortcut && known_place && ours {
        Ok(())
    } else {
        Err(format!("{} isn't a shortcut of a removed program.", path.display()))
    }
}

/* ---------------------------------------------------------------- registry */

/// Key names directly under Software that Windows or many programs share.
const SHARED_KEYS: &[&str] = &[
    "classes",
    "clients",
    "policies",
    "registeredapplications",
    "odbc",
    "openssh",
    "defaultuserenvironment",
    "wow6432node",
    "windows",
    "microsoft",
    "partner",
    "wine",
];

/// Refuses hive roots, vendor keys and Windows' own settings. Accepts
/// `HKLM`, `HKCU` and `HKU\<sid>` paths.
pub fn check_key(path: &str) -> Result<(), String> {
    let refuse = || Err(format!("{path} is shared by Windows or several programs."));
    let lower = path.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('\\').collect();
    if parts.iter().any(|part| part.is_empty() || *part == "." || *part == "..") {
        return refuse();
    }
    match parts.first().copied() {
        Some("hklm" | "hkcu") => {
            parts.remove(0);
        }
        Some("hku") if parts.len() > 2 && crate::secure_reg::is_sid(&path[4..4 + parts[1].len()]) => {
            parts.drain(..2);
        }
        _ => return refuse(),
    }
    if parts.first() != Some(&"software") {
        return refuse();
    }
    parts.remove(0);
    if parts.first() == Some(&"wow6432node") {
        parts.remove(0);
    }
    match parts.as_slice() {
        [] => refuse(),
        ["microsoft", "windows", "currentversion", "uninstall", _] => Ok(()),
        ["microsoft", ..] => refuse(),
        [only]
            if SHARED_KEYS.contains(only)
                || crate::leftovers::SHARED_VENDORS.contains(only) =>
        {
            refuse()
        }
        [first, ..] if SHARED_KEYS.contains(first) => refuse(),
        _ => Ok(()),
    }
}

/// The start-with-Windows lists, the only keys a single value is taken from.
pub fn is_startup_key(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("hku\\") {
        match rest.split_once('\\') {
            Some((sid, rest)) if crate::secure_reg::is_sid(&sid.to_ascii_uppercase()) => rest,
            _ => return false,
        }
    } else if let Some(rest) = lower.strip_prefix("hkcu\\").or(lower.strip_prefix("hklm\\")) {
        rest
    } else {
        return false;
    };
    let rest = rest.replacen("software\\wow6432node\\", "software\\", 1);
    matches!(
        rest.as_str(),
        r"software\microsoft\windows\currentversion\run"
            | r"software\microsoft\windows\currentversion\runonce"
    )
}

/* --------------------------------------------------------------- installed */

/// `Foo 2.1 (x64)` and `Foo` are the same program for this check.
pub fn plain_name(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut words = Vec::new();
    let mut depth = 0i32;
    let mut word = String::new();
    for character in lower.chars().chain(Some(' ')) {
        match character {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth > 0 => {}
            c if c.is_alphanumeric() || c == '.' || c == '+' || c == '#' => word.push(c),
            _ => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
        }
    }
    let is_noise = |word: &String| {
        matches!(word.as_str(), "x64" | "x86" | "64" | "32" | "bit" | "64bit" | "32bit" | "version")
            || word
                .strip_prefix('v')
                .unwrap_or(word)
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.')
    };
    let kept: Vec<String> = words.iter().filter(|word| !is_noise(word)).cloned().collect();
    if kept.is_empty() {
        words.join(" ")
    } else {
        kept.join(" ")
    }
}

#[derive(Debug, Clone)]
struct Program {
    id: String,
    name: String,
    plain: String,
    roots: Vec<String>,
    guessed: bool,
}

/// Every program on this PC, for all signed-in accounts.
#[derive(Debug, Clone, Default)]
pub struct Installed {
    programs: Vec<Program>,
    complete: bool,
}

impl Installed {
    pub fn read() -> Self {
        let inventory = crate::apps::discover_apps();
        let mut installed = Self::from_inventory(&inventory);
        installed.add_other_accounts();
        installed
    }

    pub fn from_inventory(inventory: &crate::apps::AppInventory) -> Self {
        let programs = inventory
            .apps
            .iter()
            .map(|app| {
                Program::new(
                    &app.id,
                    &app.name,
                    app.install_location.as_deref(),
                    app.uninstall_string.as_deref(),
                    app.display_icon.as_deref(),
                    app.source == "portable",
                )
            })
            .collect();
        Self { programs, complete: inventory.warnings.is_empty() }
    }

    /// The helper may run as another administrator, whose own list lacks
    /// programs installed only for the person who asked.
    fn add_other_accounts(&mut self) {
        let users = RegKey::predef(HKEY_USERS);
        for sid in users.enum_keys().flatten() {
            for (hive, path) in [
                ("user-64", r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
                ("user-32", r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
            ] {
                let Ok(list) = users.open_subkey(format!("{sid}\\{path}")) else { continue };
                for name in list.enum_keys().flatten() {
                    let id = format!("{hive}|{name}");
                    let Ok(entry) = list.open_subkey(&name) else { continue };
                    let text = |value: &str| entry.get_value::<String, _>(value).ok();
                    let Some(shown) = text("DisplayName") else { continue };
                    if self.programs.iter().any(|program| program.id.eq_ignore_ascii_case(&id)) {
                        continue;
                    }
                    self.programs.push(Program::new(
                        &id,
                        &shown,
                        text("InstallLocation").as_deref(),
                        text("UninstallString").as_deref(),
                        text("DisplayIcon").as_deref(),
                        false,
                    ));
                }
            }
        }
    }

    /// False when Windows couldn't list everything; absence proves nothing then.
    pub fn complete(&self) -> bool {
        self.complete
    }

    /// The installed program that is this one, under its own or a newer entry.
    /// `own_entry` ignores the program's own entry, for removing a program
    /// whose uninstaller is gone.
    pub fn still_there(&self, removed: &RemovedProgram, own_entry: bool) -> Option<&str> {
        let plain = plain_name(&removed.name);
        let home = removed.install_location.as_deref().map(key);
        self.programs
            .iter()
            .filter(|program| !(own_entry && program.id == removed.app_id))
            .filter(|program| !(program.guessed && program.is_in(home.as_deref())))
            .find(|program| {
                program.id == removed.app_id || (!plain.is_empty() && program.plain == plain)
            })
            .map(|program| program.name.as_str())
    }

    /// The installed program that uses this folder, a folder in it, or a
    /// folder around it.
    pub fn user_of(&self, folder: &str, removed: &RemovedProgram, own_entry: bool) -> Option<&str> {
        self.programs
            .iter()
            .filter(|program| !(own_entry && program.id == removed.app_id))
            .find(|program| {
                program.roots.iter().any(|root| {
                    // A portable program is only a guess from the folder itself.
                    if program.guessed && same_or_inside(root, folder) {
                        return false;
                    }
                    same_or_inside(root, folder) || same_or_inside(folder, root)
                })
            })
            .map(|program| program.name.as_str())
    }
}

impl Program {
    fn new(
        id: &str,
        name: &str,
        location: Option<&str>,
        uninstaller: Option<&str>,
        icon: Option<&str>,
        guessed: bool,
    ) -> Self {
        let roots: HashSet<String> =
            crate::process::extract_candidate_roots(location, uninstaller, icon)
                .into_iter()
                .map(|root| long_key(&root))
                .filter(|root| root.matches('\\').count() >= 1)
                .collect();
        Self {
            id: id.to_string(),
            name: name.to_string(),
            plain: plain_name(name),
            roots: roots.into_iter().collect(),
            guessed,
        }
    }

    fn is_in(&self, home: Option<&str>) -> bool {
        home.is_some_and(|home| self.roots.iter().any(|root| same_or_inside(root, home)))
    }
}

/// Comparison key with links resolved and short names (`PROGRA~1`) expanded.
pub fn long_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    let clean = Path::new(text.trim().trim_matches('"'));
    match std::fs::canonicalize(clean) {
        Ok(real) => key(real),
        Err(_) => key(clean),
    }
}

fn squash(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn is_named_after(part: &str, program: &RemovedProgram) -> bool {
    let part = squash(part);
    let name = squash(&program.name);
    let plain = squash(&plain_name(&program.name));
    !name.is_empty()
        && !part.is_empty()
        && (part == name || part == plain || (plain.len() >= 3 && part.contains(&plain)))
}

/// Ties a folder or key to the removed program: a folder it was recorded in,
/// or one named after it. Stops a mistake elsewhere from naming an unrelated
/// folder.
pub fn belongs_to(folder: &str, program: &RemovedProgram) -> bool {
    let recorded = program
        .install_location
        .iter()
        .chain(&program.folders)
        .filter(|home| !home.trim().is_empty())
        .any(|home| {
            long_key(Path::new(home)) == folder || key(home.trim().trim_matches('"')) == folder
        });
    // The last two names: "Vendor\Program" as well as "Program\bin".
    recorded || folder.rsplit('\\').take(2).any(|part| is_named_after(part, program))
}

/// Whether a shortcut carries the program's name.
pub fn names_program(file: &Path, program: &RemovedProgram) -> bool {
    file.file_stem()
        .is_some_and(|stem| is_named_after(&stem.to_string_lossy(), program))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places {
            system_drive: "c:".into(),
            windows: vec![r"c:\windows".into()],
            program_files: vec![r"c:\program files".into(), r"c:\program files (x86)".into()],
            program_data: vec![r"c:\programdata".into()],
            profiles: vec![r"c:\users".into()],
            own: vec![r"c:\programdata\cyron uninstaller".into(), r"d:\tools\cyron\cyron.exe".into()],
        }
    }

    fn folder_ok(path: &str) -> bool {
        check_folder(Path::new(path), &places()).is_ok()
    }

    #[test]
    fn program_folders_are_allowed() {
        for path in [
            r"C:\Program Files\Acme",
            r"C:\Program Files\Acme\Editor",
            r"C:\Program Files\Google\Chrome",
            r"C:\Program Files\Microsoft VS Code",
            r"C:\Program Files (x86)\Common Files\Acme",
            r"C:\ProgramData\Acme",
            r"C:\Users\ana\AppData\Local\Acme",
            r"C:\Users\ana\AppData\Local\Programs\Acme",
            r"C:\Users\ana\AppData\Local\Temp\acme\app",
            r"C:\Users\ana\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Acme",
            r"C:\Users\ana\acme",
            r"D:\Games\Acme",
            r"\\?\C:\Program Files\Acme",
        ] {
            assert!(folder_ok(path), "{path}");
        }
    }

    #[test]
    fn windows_and_shared_folders_are_refused() {
        for path in [
            r"C:\",
            r"C:\Windows",
            r"C:\Windows\System32\drivers",
            r"\\?\C:\WINDOWS\Temp\x",
            r"C:\Program Files",
            r"C:\Program Files\Common Files",
            r"C:\Program Files\Common Files\Microsoft Shared",
            r"C:\Program Files\Common Files\System\Ole DB",
            r"C:\Program Files\Windows Defender",
            r"C:\Program Files\Windows Defender\Offline",
            r"C:\Program Files\WindowsApps\Acme_1.0",
            r"C:\Program Files\Google",
            r"C:\Program Files\dotnet",
            r"C:\Program Files\dotnet\shared",
            r"C:\ProgramData",
            r"C:\ProgramData\Microsoft",
            r"C:\ProgramData\Microsoft\Windows",
            r"C:\ProgramData\Microsoft\Crypto",
            r"C:\Users\ana\AppData\Roaming\Microsoft\Protect",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Startup",
            r"C:\ProgramData\Package Cache",
            r"C:\ProgramData\Package Cache\{guid}",
            r"C:\ProgramData\Cyron Uninstaller\Recently removed",
            r"C:\Users",
            r"C:\Users\ana",
            r"C:\Users\ana\Documents",
            r"C:\Users\ana\Documents\Acme",
            r"C:\Users\ana\OneDrive - Work\Acme",
            r"C:\Users\ana\AppData",
            r"C:\Users\ana\AppData\Local",
            r"C:\Users\ana\AppData\Local\Packages",
            r"C:\Users\ana\AppData\Local\Packages\Acme_x",
            r"C:\Users\ana\AppData\Local\Programs",
            r"C:\Users\ana\AppData\Roaming\Microsoft",
            r"C:\Users\ana\AppData\Roaming\Microsoft\Windows",
            r"C:\Users\ana\AppData\Roaming\dev.cyron.uninstaller\quarantine",
            r"C:\Acme",
            r"C:\$Recycle.Bin\S-1-5-18",
            r"C:\Recovery\WindowsRE",
            r"D:\tools",
            r"D:\tools\Cyron",
            r"\\server\share\Acme",
            r"Acme\bin",
        ] {
            assert!(!folder_ok(path), "{path}");
        }
    }

    #[test]
    fn only_shortcuts_are_removed_as_files() {
        let ok = |path: &str| check_file(Path::new(path), &places()).is_ok();
        assert!(ok(r"C:\Users\Public\Desktop\Acme.lnk"));
        assert!(ok(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Acme.lnk"));
        assert!(!ok(r"C:\Users\ana\Desktop\Acme.docx"));
        assert!(!ok(r"C:\Users\ana\Desktop\Work\Acme.lnk"));
        assert!(!ok(r"C:\Users\ana\Documents\Acme.lnk"));
        assert!(!ok(r"C:\Windows\Acme.lnk"));
    }

    #[test]
    fn registry_keys_shared_by_programs_are_refused() {
        for path in [
            r"HKLM\Software\Acme",
            r"HKLM\Software\Acme\Editor",
            r"HKLM\SOFTWARE\WOW6432Node\Acme",
            r"HKCU\Software\Google\Chrome",
            r"HKU\S-1-5-21-1-2-3-1001\Software\Acme",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Acme",
        ] {
            assert!(check_key(path).is_ok(), "{path}");
        }
        for path in [
            r"HKLM",
            r"HKLM\Software",
            r"HKLM\Software\Microsoft",
            r"HKLM\SOFTWARE\WOW6432Node",
            r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Acme",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Acme\Sub",
            r"HKLM\SOFTWARE\Classes\Acme",
            r"HKLM\SOFTWARE\Policies\Acme",
            r"HKLM\Software\Google",
            r"HKLM\SYSTEM\CurrentControlSet\Services\Acme",
            r"HKU\.DEFAULT\Software\Acme",
            r"HKLM\Software\\Acme",
            r"HKCR\Acme",
        ] {
            assert!(check_key(path).is_err(), "{path}");
        }
    }

    #[test]
    fn startup_lists_are_recognised() {
        assert!(is_startup_key(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run"));
        assert!(is_startup_key(
            r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"
        ));
        assert!(is_startup_key(
            r"HKU\S-1-5-21-1-2-3-1001\Software\Microsoft\Windows\CurrentVersion\Run"
        ));
        assert!(!is_startup_key(r"HKLM\Software\Microsoft\Windows\CurrentVersion"));
        assert!(!is_startup_key(r"HKLM\Software\Acme\Run"));
    }

    #[test]
    fn names_ignore_versions_and_architecture() {
        assert_eq!(plain_name("Acme Editor 2.1.0 (x64)"), "acme editor");
        assert_eq!(plain_name("Acme Editor v3 64-bit"), "acme editor");
        assert_eq!(plain_name("7-Zip 24.08"), "zip");
        assert_eq!(plain_name("1.2.3"), "1.2.3");
    }

    fn removed(name: &str, home: Option<&str>) -> RemovedProgram {
        RemovedProgram {
            app_id: "machine-64|old".into(),
            name: name.into(),
            publisher: Some("Acme".into()),
            install_location: home.map(Into::into),
            folders: vec![r"D:\Tools\AE uninstall".into()],
        }
    }

    #[test]
    fn a_folder_must_be_tied_to_the_program() {
        let program = removed("Acme Editor 2.1", Some(r"C:\Program Files\AE"));
        assert!(belongs_to(r"c:\program files\ae", &program));
        assert!(belongs_to(r"c:\programdata\acme\acme editor", &program));
        assert!(belongs_to(r"c:\users\ana\appdata\roaming\acmeeditor", &program));
        assert!(belongs_to(r"d:\tools\ae uninstall", &program));
        assert!(belongs_to(r"hklm\software\acme\acme editor", &program));
        assert!(!belongs_to(r"c:\program files\other", &program));
        assert!(!belongs_to(r"hklm\software\acme", &program));
        assert!(!belongs_to(r"c:\users\ana\appdata\local", &program));
        assert!(!belongs_to(r"c:\programdata\acme", &program));
    }

    fn installed(id: &str, name: &str, home: &str, guessed: bool) -> Installed {
        Installed {
            programs: vec![Program {
                id: id.into(),
                name: name.into(),
                plain: plain_name(name),
                roots: vec![key(home)],
                guessed,
            }],
            complete: true,
        }
    }

    #[test]
    fn a_program_that_is_still_installed_is_noticed() {
        let gone = removed("Acme Editor 2.1", Some(r"C:\Program Files\Acme\Editor"));
        // An update gives the same program a new entry.
        let updated = installed("machine-64|new", "Acme Editor 2.2", r"C:\Program Files\AE", false);
        assert_eq!(updated.still_there(&gone, false), Some("Acme Editor 2.2"));
        let same = installed("machine-64|old", "Renamed", r"C:\x\y", false);
        assert!(same.still_there(&gone, false).is_some());
        assert!(same.still_there(&gone, true).is_none());
        let other = installed("machine-64|p", "Acme Player", r"C:\Program Files\Acme\Player", false);
        assert!(other.still_there(&gone, false).is_none());
    }

    #[test]
    fn folders_of_installed_programs_are_noticed() {
        let gone = removed("Acme Editor", None);
        let player = installed("p", "Acme Player", r"C:\Program Files\Acme\Player", false);
        assert!(player.user_of(r"c:\program files\acme", &gone, false).is_some());
        assert!(player.user_of(r"c:\program files\acme\player\data", &gone, false).is_some());
        assert!(player.user_of(r"c:\program files\acme\editor", &gone, false).is_none());
        // What is left of the removed program can look like a portable one.
        let guess = installed("g", "editor", r"C:\Program Files\Acme\Editor", true);
        assert!(guess.user_of(r"c:\program files\acme\editor", &gone, false).is_none());
    }
}
