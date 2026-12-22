//! Registry keys as undoable leftovers.
//!
//! Keys are opened one name at a time without following registry links, read
//! into a lossless record (every value type, not just the ones `.reg` files
//! handle well), and only then deleted through the handles that were checked.
//! With `rights` set the caller holds [`crate::secure_fs::BackupRights`], which
//! opens keys whatever their permissions.

use serde::{Deserialize, Serialize};
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::System::Registry::{NtDeleteKey, NtOpenKeyEx};
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, RtlNtStatusToDosError, HANDLE, UNICODE_STRING,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::System::Registry::{
    RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegFlushKey,
    RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const KEY_READ: u32 = 0x2_0019;
const KEY_WRITE: u32 = 0x2_0006;
const DELETE: u32 = 0x1_0000;
const OPTION_BACKUP_RESTORE: u32 = 0x4;
const OPTION_OPEN_LINK: u32 = 0x8;
const MAX_KEYS: usize = 50_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegRefusal {
    Missing,
    Denied,
    /// A registry link; following it could reach another program's keys.
    Link,
    /// Something is there already, so nothing was put back over it.
    Exists,
    Other(i32),
}

impl RegRefusal {
    fn from_code(code: u32) -> Self {
        match code {
            2 | 3 | 1018 => Self::Missing,
            5 | 1314 => Self::Denied,
            other => Self::Other(other as i32),
        }
    }
}

impl std::fmt::Display for RegRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "it is no longer there"),
            Self::Denied => write!(f, "Windows denied access"),
            Self::Link => write!(f, "it is a registry link"),
            Self::Exists => write!(f, "something is already there"),
            Self::Other(code) => write!(f, "{}", std::io::Error::from_raw_os_error(*code)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegValueData {
    pub name: String,
    pub kind: u32,
    /// Raw bytes in hex.
    pub data: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegTree {
    pub name: String,
    pub values: Vec<RegValueData>,
    pub keys: Vec<RegTree>,
}

impl RegTree {
    pub fn key_count(&self) -> u64 {
        1 + self.keys.iter().map(RegTree::key_count).sum::<u64>()
    }

    pub fn string_value(&self, name: &str) -> Option<String> {
        let value = self
            .values
            .iter()
            .find(|value| value.name.eq_ignore_ascii_case(name) && matches!(value.kind, 1 | 2))?;
        let units: Vec<u16> = from_hex(&value.data)?
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units).trim_end_matches('\0').to_string())
    }

    pub fn dword_value(&self, name: &str) -> Option<u32> {
        let value = self
            .values
            .iter()
            .find(|value| value.name.eq_ignore_ascii_case(name) && value.kind == 4)?;
        let bytes = from_hex(&value.data)?;
        Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
    }
}

fn to_hex(bytes: &[u8]) -> String {
    crate::leftovers::hex_digest(bytes)
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.len() % 2 != 0 {
        return None;
    }
    text.chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

struct Key(HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The signed-in account's SID, e.g. `S-1-5-21-…`.
pub fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = Key(token);
        let mut buffer = [0u64; 64];
        let mut length = 0u32;
        if GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(&buffer) as u32,
            &mut length,
        ) == 0
        {
            return None;
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return None;
        }
        let mut length = 0usize;
        while *text.add(length) != 0 {
            length += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Some(sid)
    }
}

pub fn is_sid(text: &str) -> bool {
    text.starts_with("S-1-")
        && text.len() <= 184
        && text[2..].bytes().all(|byte| byte.is_ascii_digit() || byte == b'-')
}

/// Splits `HKLM\Software\X` into the kernel root and the names under it.
fn split(path: &str) -> Result<(String, Vec<&str>), RegRefusal> {
    let bad = RegRefusal::Other(87);
    let mut parts = path.split('\\');
    let hive = parts.next().unwrap_or_default().to_ascii_uppercase();
    let root = match hive.as_str() {
        "HKLM" => r"\Registry\Machine".to_string(),
        "HKCU" => format!(r"\Registry\User\{}", current_user_sid().ok_or(bad)?),
        "HKU" => {
            let sid = parts.next().filter(|sid| is_sid(sid)).ok_or(bad)?;
            format!(r"\Registry\User\{sid}")
        }
        _ => return Err(bad),
    };
    let names: Vec<&str> = parts.collect();
    if names.is_empty() || names.iter().any(|name| name.is_empty() || name.len() > 255) {
        return Err(bad);
    }
    Ok((root, names))
}

fn nt_open(root: Option<&Key>, name: &str, access: u32, rights: bool) -> Result<Key, RegRefusal> {
    let wide: Vec<u16> = name.encode_utf16().collect();
    let text = UNICODE_STRING {
        Length: (wide.len() * 2) as u16,
        MaximumLength: (wide.len() * 2) as u16,
        Buffer: wide.as_ptr() as *mut u16,
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: root.map_or(null_mut(), |key| key.0),
        ObjectName: &text,
        Attributes: 0x40,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let options = OPTION_OPEN_LINK | if rights { OPTION_BACKUP_RESTORE } else { 0 };
    let mut handle: HANDLE = null_mut();
    // SAFETY: every pointer outlives the call; `handle` is used only on success.
    let status = unsafe { NtOpenKeyEx(&mut handle, access, &attributes, options) };
    if status < 0 {
        return Err(RegRefusal::from_code(unsafe { RtlNtStatusToDosError(status) }));
    }
    let key = Key(handle);
    if key.is_link() {
        return Err(RegRefusal::Link);
    }
    Ok(key)
}

fn open(path: &str, access: u32, rights: bool) -> Result<Key, RegRefusal> {
    let (root, names) = split(path)?;
    let mut current = nt_open(None, &root, KEY_READ, rights)?;
    for (index, name) in names.iter().enumerate() {
        let wanted = if index + 1 == names.len() { access } else { KEY_READ };
        current = nt_open(Some(&current), name, wanted, rights)?;
    }
    Ok(current)
}

impl Key {
    fn is_link(&self) -> bool {
        let name: Vec<u16> = "SymbolicLinkValue\0".encode_utf16().collect();
        let mut kind = 0u32;
        let found = unsafe {
            RegQueryValueExW(self.0 as _, name.as_ptr(), null(), &mut kind, null_mut(), null_mut())
        };
        found == 0 && kind == 6
    }

    fn names(&self) -> Result<Vec<String>, RegRefusal> {
        let mut names = Vec::new();
        for index in 0u32.. {
            let mut buffer = [0u16; 256];
            let mut length = buffer.len() as u32;
            let code = unsafe {
                RegEnumKeyExW(
                    self.0 as _,
                    index,
                    buffer.as_mut_ptr(),
                    &mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            match code {
                0 => names.push(
                    // A name that can't be written down can't be put back.
                    String::from_utf16(&buffer[..length as usize])
                        .map_err(|_| RegRefusal::Other(87))?,
                ),
                259 => break,
                other => return Err(RegRefusal::from_code(other)),
            }
        }
        Ok(names)
    }

    fn values(&self) -> Result<Vec<RegValueData>, RegRefusal> {
        let mut longest_name = 0u32;
        let mut longest_data = 0u32;
        let code = unsafe {
            RegQueryInfoKeyW(
                self.0 as _,
                null_mut(),
                null_mut(),
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut longest_name,
                &mut longest_data,
                null_mut(),
                null_mut(),
            )
        };
        if code != 0 {
            return Err(RegRefusal::from_code(code));
        }
        if longest_data as usize > MAX_BYTES {
            return Err(RegRefusal::Other(234));
        }
        let mut values = Vec::new();
        for index in 0u32.. {
            let mut name = vec![0u16; longest_name as usize + 2];
            let mut data = vec![0u8; longest_data as usize + 8];
            let mut name_length = name.len() as u32;
            let mut data_length = data.len() as u32;
            let mut kind = 0u32;
            let code = unsafe {
                RegEnumValueW(
                    self.0 as _,
                    index,
                    name.as_mut_ptr(),
                    &mut name_length,
                    null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_length,
                )
            };
            match code {
                0 => values.push(RegValueData {
                    name: String::from_utf16(&name[..name_length as usize])
                        .map_err(|_| RegRefusal::Other(87))?,
                    kind,
                    data: to_hex(&data[..data_length as usize]),
                }),
                259 => break,
                other => return Err(RegRefusal::from_code(other)),
            }
        }
        Ok(values)
    }

    fn read(
        &self,
        name: String,
        rights: bool,
        depth: usize,
        keys: &mut usize,
        bytes: &mut usize,
    ) -> Result<RegTree, RegRefusal> {
        *keys += 1;
        if depth > MAX_DEPTH || *keys > MAX_KEYS {
            return Err(RegRefusal::Other(234));
        }
        let values = self.values()?;
        *bytes += values.iter().map(|value| value.data.len() / 2).sum::<usize>();
        if *bytes > MAX_BYTES {
            return Err(RegRefusal::Other(234));
        }
        let mut children = Vec::new();
        for child in self.names()? {
            let key = nt_open(Some(self), &child, KEY_READ, rights)?;
            children.push(key.read(child, rights, depth + 1, keys, bytes)?);
        }
        Ok(RegTree { name, values, keys: children })
    }

    fn delete(self, rights: bool) -> Result<(), RegRefusal> {
        for child in self.names()? {
            nt_open(Some(&self), &child, KEY_READ | DELETE, rights)?.delete(rights)?;
        }
        let status = unsafe { NtDeleteKey(self.0) };
        if status < 0 {
            return Err(RegRefusal::from_code(unsafe { RtlNtStatusToDosError(status) }));
        }
        Ok(())
    }

    fn write(&self, tree: &RegTree, rights: bool) -> Result<(), RegRefusal> {
        for value in &tree.values {
            self.set(value)?;
        }
        for child in &tree.keys {
            let key = self.create(&child.name, rights)?;
            key.write(child, rights)?;
        }
        Ok(())
    }

    fn set(&self, value: &RegValueData) -> Result<(), RegRefusal> {
        let name: Vec<u16> = value.name.encode_utf16().chain(Some(0)).collect();
        let data = from_hex(&value.data).ok_or(RegRefusal::Other(13))?;
        let code = unsafe {
            RegSetValueExW(self.0 as _, name.as_ptr(), 0, value.kind, data.as_ptr(), data.len() as u32)
        };
        if code == 0 {
            Ok(())
        } else {
            Err(RegRefusal::from_code(code))
        }
    }

    fn create(&self, name: &str, rights: bool) -> Result<Key, RegRefusal> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let mut key = null_mut();
        let code = unsafe {
            RegCreateKeyExW(
                self.0 as _,
                wide.as_ptr(),
                0,
                null(),
                if rights { OPTION_BACKUP_RESTORE } else { 0 },
                KEY_READ | KEY_WRITE,
                null(),
                &mut key,
                null_mut(),
            )
        };
        if code == 0 {
            Ok(Key(key as HANDLE))
        } else {
            Err(RegRefusal::from_code(code))
        }
    }
}

/// Reads a whole key so it can be put back later.
pub fn read_tree(path: &str, rights: bool) -> Result<RegTree, RegRefusal> {
    let key = open(path, KEY_READ, rights)?;
    let name = path.rsplit('\\').next().unwrap_or_default().to_string();
    key.read(name, rights, 0, &mut 0, &mut 0)
}

/// Whether this process may delete the key and everything in it.
pub fn can_delete(path: &str) -> bool {
    fn check(key: &Key, budget: &mut usize) -> bool {
        let Ok(names) = key.names() else { return false };
        names.iter().all(|name| {
            if *budget == 0 {
                return true;
            }
            *budget -= 1;
            nt_open(Some(key), name, KEY_READ | DELETE, false)
                .is_ok_and(|child| check(&child, budget))
        })
    }
    open(path, KEY_READ | DELETE, false).is_ok_and(|key| check(&key, &mut 2_000))
}

pub fn exists(path: &str) -> bool {
    !matches!(open(path, KEY_READ, false), Err(RegRefusal::Missing))
}

/// Deletes a key and everything in it. Call only after [`read_tree`] was saved.
pub fn delete_tree(path: &str, rights: bool) -> Result<(), RegRefusal> {
    open(path, KEY_READ | DELETE, rights)?.delete(rights)
}

/// Puts a saved key back. Refuses when a key is already there.
pub fn restore_tree(path: &str, tree: &RegTree, rights: bool) -> Result<(), RegRefusal> {
    match open(path, KEY_READ, rights) {
        Err(RegRefusal::Missing) => {}
        Ok(_) => return Err(RegRefusal::Exists),
        Err(other) => return Err(other),
    }
    let (root, names) = split(path)?;
    let mut current = nt_open(None, &root, KEY_READ, rights)?;
    for (index, name) in names.iter().enumerate() {
        // Write access is asked for only where something has to be created.
        let missing_next = |key: &Key| {
            index + 1 < names.len()
                && matches!(
                    nt_open(Some(key), names[index + 1], KEY_READ, rights),
                    Err(RegRefusal::Missing)
                )
        };
        current = match nt_open(Some(&current), name, KEY_READ, rights) {
            Ok(key) if missing_next(&key) => {
                nt_open(Some(&current), name, KEY_READ | KEY_WRITE, rights)?
            }
            Ok(key) => key,
            Err(RegRefusal::Missing) => current.create(name, rights)?,
            Err(other) => return Err(other),
        };
    }
    current.write(tree, rights)?;
    unsafe { RegFlushKey(current.0 as _) };
    Ok(())
}

/// Reads one value of a key.
pub fn read_value(path: &str, name: &str, rights: bool) -> Result<RegValueData, RegRefusal> {
    open(path, KEY_READ, rights)?
        .values()?
        .into_iter()
        .find(|value| value.name.eq_ignore_ascii_case(name))
        .ok_or(RegRefusal::Missing)
}

pub fn can_write(path: &str) -> bool {
    open(path, KEY_READ | KEY_WRITE, false).is_ok()
}

pub fn delete_value(path: &str, name: &str, rights: bool) -> Result<(), RegRefusal> {
    let key = open(path, KEY_READ | KEY_WRITE, rights)?;
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    match unsafe { RegDeleteValueW(key.0 as _, wide.as_ptr()) } {
        0 => Ok(()),
        code => Err(RegRefusal::from_code(code)),
    }
}

pub fn restore_value(path: &str, value: &RegValueData, rights: bool) -> Result<(), RegRefusal> {
    match read_value(path, &value.name, rights) {
        Err(RegRefusal::Missing) => {}
        Ok(existing) if existing == *value => return Ok(()),
        Ok(_) => return Err(RegRefusal::Exists),
        Err(other) => return Err(other),
    }
    open(path, KEY_READ | KEY_WRITE, rights)?.set(value)
}

/// Writes a saved key's values into a key that exists, creating subkeys that
/// are missing. Used to undo a delete that stopped halfway, and to fill in a
/// service Windows has just registered again.
pub fn merge_tree(path: &str, tree: &RegTree, rights: bool) -> Result<(), RegRefusal> {
    match open(path, KEY_READ | KEY_WRITE, rights) {
        Ok(key) => key.write(tree, rights),
        Err(RegRefusal::Missing) => restore_tree(path, tree, rights),
        Err(other) => Err(other),
    }
}
