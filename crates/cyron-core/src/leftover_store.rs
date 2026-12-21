//! Where removed leftovers wait, and what it takes to put them back.
//!
//! Leftovers this account may move itself go to Cyron's ordinary quarantine
//! under `%APPDATA%`. Whatever needed administrator rights goes to a folder in
//! ProgramData that only administrators can change. If it went to the user's
//! own folder instead, any program could swap a file there and have it put
//! back into Program Files with raised rights.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{GetLastError, LocalFree, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

use crate::leftover_guard::{program_data_folder, RemovedProgram};
use crate::leftover_system::{SavedService, SavedTask};
use crate::secure_fs;
use crate::secure_reg::{RegTree, RegValueData};

pub const UNDO_FILE: &str = "undo.json";

/// Full control for Windows and administrators, read for everyone else, and
/// nothing taken over from ProgramData, where any account may add folders.
const RULES: &str = "(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";

/* --------------------------------------------------------------- locations */

pub fn store_folder() -> PathBuf {
    program_data_folder().join("Cyron Uninstaller")
}

fn protected_path() -> PathBuf {
    store_folder().join("Recently removed")
}

fn results_path() -> PathBuf {
    store_folder().join("Results")
}

/// The protected quarantine, if it exists and only administrators could have
/// filled it.
pub fn protected_root() -> Option<PathBuf> {
    let root = protected_path();
    (is_trusted(&store_folder()) && root.is_dir()).then_some(root)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn security_text(path: &Path) -> Option<String> {
    unsafe {
        let mut descriptor = null_mut();
        let parts = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        if GetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            parts,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        ) != 0
        {
            return None;
        }
        let mut text = null_mut();
        let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            parts,
            &mut text,
            null_mut(),
        );
        LocalFree(descriptor);
        if ok == 0 {
            return None;
        }
        let mut length = 0usize;
        while *text.add(length) != 0 {
            length += 1;
        }
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Some(value)
    }
}

/// `O:BAD:P(A;…)…` with exactly our rules, owned by administrators or Windows.
fn is_our_security(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("O:BA").or_else(|| text.strip_prefix("O:SY")) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix("D:") else { return false };
    let Some(open) = rest.find('(') else { return false };
    rest[..open].contains('P') && rest[open..] == *RULES
}

fn is_trusted(folder: &Path) -> bool {
    let plain = secure_fs::open(folder, 0)
        .and_then(|handle| handle.stat(folder))
        .is_ok_and(|stat| stat.is_dir() && !stat.is_link());
    plain && security_text(folder).is_some_and(|text| is_our_security(&text))
}

fn create_protected(folder: &Path) -> Result<bool, String> {
    let rules = format!("O:BAG:BAD:P{RULES}");
    let rules: Vec<u16> = rules.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut descriptor = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let ok = CreateDirectoryW(wide(folder).as_ptr(), &attributes);
        let code = GetLastError();
        LocalFree(descriptor);
        if ok != 0 {
            Ok(true)
        } else if code == ERROR_ALREADY_EXISTS {
            Ok(false)
        } else {
            Err(std::io::Error::from_raw_os_error(code as i32).to_string())
        }
    }
}

/// Creates the protected quarantine. Only an elevated process can. A folder
/// someone else put there first is moved out of the way, never trusted.
pub fn prepare_protected() -> Result<PathBuf, String> {
    let folder = store_folder();
    let failed = |why: String| {
        format!("Cyron couldn't make a safe place to keep the removed files: {why}")
    };
    if !create_protected(&folder).map_err(failed)? && !is_trusted(&folder) {
        set_aside(&folder).map_err(|error| failed(error.to_string()))?;
        if !create_protected(&folder).map_err(failed)? {
            return Err(failed("another program keeps putting a folder there".into()));
        }
    }
    if !is_trusted(&folder) {
        return Err(failed("Windows didn't apply its protection".into()));
    }
    for inner in [protected_path(), results_path()] {
        match fs::create_dir(&inner) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(failed(error.to_string()));
            }
            _ => {}
        }
    }
    Ok(protected_path())
}

fn set_aside(folder: &Path) -> Result<(), secure_fs::FsError> {
    let nonce = crate::leftovers::generate_crypto_nonce(6);
    let parent = secure_fs::open(folder.parent().unwrap_or(folder), secure_fs::ACCESS_LIST)?;
    secure_fs::open(folder, secure_fs::ACCESS_DELETE)?.move_into(
        &parent,
        std::ffi::OsStr::new(&format!("Cyron Uninstaller.untrusted-{nonce}")),
        folder,
    )
}

/// The elevated helper answers through a file only administrators can write,
/// so nothing else can fake a result.
pub fn write_result(nonce: &str, json: &[u8]) -> Result<(), String> {
    let folder = results_path();
    // Old answers were read long ago.
    if let Ok(entries) = fs::read_dir(&folder) {
        for entry in entries.flatten() {
            let _ = fs::remove_file(entry.path());
        }
    }
    let path = folder.join(format!("{nonce}.json"));
    write_whole(&path, json)
}

pub fn read_result(nonce: &str) -> Option<Vec<u8>> {
    is_trusted(&store_folder())
        .then(|| fs::read(results_path().join(format!("{nonce}.json"))).ok())
        .flatten()
}

fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temp = path.with_extension("tmp");
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    };
    write().map_err(|error| format!("Could not write {}: {error}", path.display()))
}

/* -------------------------------------------------------------------- undo */

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedKey {
    pub path: String,
    pub tree: RegTree,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedValue {
    pub path: String,
    pub value: RegValueData,
}

/// Everything in a batch besides its files. Written before each step, so a
/// crash can never lose a setting that was already deleted.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UndoRecord {
    pub program: RemovedProgram,
    pub keys: Vec<SavedKey>,
    pub values: Vec<SavedValue>,
    pub services: Vec<SavedService>,
    pub tasks: Vec<SavedTask>,
    /// Folders that were deleted because everything in them had been moved.
    pub folders: Vec<String>,
    /// How many files a stored folder holds, by its name in the batch.
    pub counts: HashMap<String, u64>,
}

impl UndoRecord {
    pub fn settings(&self) -> u64 {
        (self.keys.len() + self.values.len() + self.services.len() + self.tasks.len()) as u64
    }

    pub fn save(&self, batch: &Path) -> Result<(), String> {
        let json = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        write_whole(&batch.join(UNDO_FILE), &json)
    }

    pub fn read(batch: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(batch.join(UNDO_FILE)).ok()?).ok()
    }

    pub fn exists(batch: &Path) -> bool {
        batch.join(UNDO_FILE).is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_protection_is_trusted() {
        assert!(is_our_security(&format!("O:BAD:P{RULES}")));
        assert!(is_our_security(&format!("O:SYD:PAI{RULES}")));
        // Owned by an ordinary account: it could change the rules any time.
        assert!(!is_our_security(&format!("O:S-1-5-21-1-2-3-1001D:P{RULES}")));
        // Still taking over rules from ProgramData.
        assert!(!is_our_security(&format!("O:BAD:AI{RULES}")));
        assert!(!is_our_security(&format!("O:BAD:P{RULES}(A;OICI;FA;;;BU)")));
        assert!(!is_our_security("O:BAD:P(A;OICI;FA;;;WD)"));
        assert!(!is_our_security("O:BAD:"));
    }
}
