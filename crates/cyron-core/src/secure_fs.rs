//! Handle-based file operations for removing and putting back leftovers.
//!
//! Leftover cleanup can run with administrator rights, so a path is never
//! trusted twice. Every open starts at the drive root and walks one folder at
//! a time without following links, and every move acts on the handle that was
//! checked, not on its name. Swapping a folder for a junction in between
//! therefore can't redirect a move to another place.
//!
//! With [`BackupRights`] an elevated process may move files that belong to
//! another account or to TrustedInstaller. Owner and permissions are left
//! exactly as they are, so putting a file back restores it fully.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{NtCreateFile, NtSetInformationFile};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, RtlNtStatusToDosError, HANDLE, LUID,
    UNICODE_STRING,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, ImpersonateSelf, LookupPrivilegeValueW, RevertToSelf,
    SecurityImpersonation, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    BackupRead, BackupWrite, FileDispositionInfo, FileDispositionInfoEx, FileIdBothDirectoryInfo,
    FileIdBothDirectoryRestartInfo, FlushFileBuffers, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, SetFileInformationByHandle,
    BY_HANDLE_FILE_INFORMATION, FILE_ID_BOTH_DIR_INFO,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

pub const ACCESS_DELETE: u32 = 0x0001_0000;
const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;
const SYNCHRONIZE: u32 = 0x0010_0000;
pub const ACCESS_LIST: u32 = 0x1; // FILE_LIST_DIRECTORY / FILE_READ_DATA
const ACCESS_WRITE_DATA: u32 = 0x2;
const ACCESS_APPEND: u32 = 0x4;
const ACCESS_READ_EA: u32 = 0x8;
const ACCESS_WRITE_EA: u32 = 0x10;
pub const ACCESS_ATTRIBUTES: u32 = 0x80;
const ACCESS_WRITE_ATTRIBUTES: u32 = 0x100;

const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;
const SHARE_ALL: u32 = 7;

const FILE_OPEN: u32 = 1;
const FILE_CREATE: u32 = 2;
const OPT_DIRECTORY: u32 = 0x1;
const OPT_SYNC: u32 = 0x20;
const OPT_NON_DIRECTORY: u32 = 0x40;
const OPT_DELETE_ON_CLOSE: u32 = 0x1000;
const OPT_BACKUP: u32 = 0x4000;
const OPT_NO_RECALL: u32 = 0x40_0000;
const OPT_REPARSE: u32 = 0x20_0000;
const FILE_RENAME_INFORMATION_CLASS: i32 = 10;

const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_REPARSE: u32 = 0x400;

/* ------------------------------------------------------------------ errors */

/// Why Windows refused one step, sorted into the cases cleanup treats
/// differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The path runs through a junction or symbolic link.
    Link,
    /// Nothing is there any more.
    Missing,
    /// The account isn't allowed to.
    Denied,
    /// Another program has it open.
    InUse,
    NotEmpty,
    Exists,
    OtherVolume,
    /// The path isn't a plain local path, or it leads somewhere else.
    Unsupported,
    Other,
}

#[derive(Debug, Clone)]
pub struct FsError {
    pub refusal: Refusal,
    /// Windows error code, 0 when Cyron itself refused.
    pub code: i32,
    pub path: PathBuf,
}

impl FsError {
    fn new(refusal: Refusal, path: &Path) -> Self {
        Self { refusal, code: 0, path: path.to_path_buf() }
    }

    fn os(code: i32, path: &Path) -> Self {
        let refusal = match code {
            2 | 3 | 123 => Refusal::Missing,
            5 | 19 | 1314 => Refusal::Denied,
            32 | 33 | 303 | 1224 => Refusal::InUse,
            145 => Refusal::NotEmpty,
            80 | 183 => Refusal::Exists,
            17 => Refusal::OtherVolume,
            _ => Refusal::Other,
        };
        Self { refusal, code, path: path.to_path_buf() }
    }

    fn last(path: &Path) -> Self {
        Self::os(unsafe { GetLastError() } as i32, path)
    }
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match self.refusal {
            Refusal::Link => write!(f, "{path} is reached through a link"),
            Refusal::Missing => write!(f, "{path} is no longer there"),
            Refusal::Denied => write!(f, "Windows denied access to {path}"),
            Refusal::InUse => write!(f, "{path} is open in another program"),
            Refusal::NotEmpty => write!(f, "{path} is not empty"),
            Refusal::Exists => write!(f, "{path} already exists"),
            Refusal::OtherVolume => write!(f, "{path} is on another drive"),
            Refusal::Unsupported => write!(f, "{path} is not a plain folder on a local drive"),
            Refusal::Other => write!(
                f,
                "{path}: {}",
                std::io::Error::from_raw_os_error(self.code)
            ),
        }
    }
}

type FsResult<T> = Result<T, FsError>;

/* ----------------------------------------------------------------- handles */

/// An open file or folder. Closed on drop.
pub struct Handle(HANDLE);

// A kernel handle may be used from any thread.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// What a handle points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub volume: u32,
    pub index: u64,
    pub created: u64,
    pub size: u64,
    pub attributes: u32,
    pub links: u32,
}

impl Stat {
    pub fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }
    pub fn is_link(&self) -> bool {
        self.attributes & ATTR_REPARSE != 0
    }
    /// The same object, whatever its size or attributes are now.
    pub fn same_object(&self, other: &Stat) -> bool {
        self.volume == other.volume && self.index == other.index && self.created == other.created
    }
}

/// One name inside a folder.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: OsString,
    pub size: u64,
    pub attributes: u32,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }
    pub fn is_link(&self) -> bool {
        self.attributes & ATTR_REPARSE != 0
    }
}

fn nt_open(
    root: Option<&Handle>,
    name: &[u16],
    access: u32,
    share: u32,
    disposition: u32,
    options: u32,
    shown: &Path,
) -> FsResult<Handle> {
    if name.len() * 2 > u16::MAX as usize - 2 {
        return Err(FsError::new(Refusal::Unsupported, shown));
    }
    let text = UNICODE_STRING {
        Length: (name.len() * 2) as u16,
        MaximumLength: (name.len() * 2) as u16,
        Buffer: name.as_ptr() as *mut u16,
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: root.map_or(null_mut(), |handle| handle.0),
        ObjectName: &text,
        Attributes: 0x40, // OBJ_CASE_INSENSITIVE
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    // Windows refuses "don't fetch from the cloud" together with "must be a folder".
    let no_recall = if options & OPT_DIRECTORY == 0 { OPT_NO_RECALL } else { 0 };
    let mut handle: HANDLE = null_mut();
    let mut status_block = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer outlives the call and `handle` is only used on success.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attributes,
            &mut status_block,
            null(),
            0x80, // FILE_ATTRIBUTE_NORMAL
            share,
            disposition,
            options | OPT_SYNC | OPT_REPARSE | OPT_BACKUP | no_recall,
            null(),
            0,
        )
    };
    if status < 0 {
        return Err(FsError::os(unsafe { RtlNtStatusToDosError(status) } as i32, shown));
    }
    Ok(Handle(handle))
}

/// Splits `C:\a\b` into its drive letter and names. Anything that isn't a
/// plain drive path (UNC, device, relative, `..`, alternate stream) is refused.
fn split(path: &Path) -> FsResult<(char, Vec<Vec<u16>>)> {
    let refuse = || FsError::new(Refusal::Unsupported, path);
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    const VERBATIM: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    let rest = wide.strip_prefix(&VERBATIM[..]).unwrap_or(&wide);
    let drive = match rest {
        [letter, colon, slash, ..]
            if *colon == b':' as u16
                && (*slash == b'\\' as u16 || *slash == b'/' as u16)
                && *letter < 128
                && (*letter as u8).is_ascii_alphabetic() =>
        {
            (*letter as u8).to_ascii_uppercase() as char
        }
        _ => return Err(refuse()),
    };
    let mut names = Vec::new();
    for part in rest[3..].split(|unit| *unit == b'\\' as u16 || *unit == b'/' as u16) {
        if part.is_empty() {
            continue;
        }
        let dots = part.iter().all(|unit| *unit == b'.' as u16);
        if dots || part.contains(&(b':' as u16)) || part.contains(&0) {
            return Err(refuse());
        }
        names.push(part.to_vec());
    }
    if names.is_empty() {
        return Err(refuse());
    }
    Ok((drive, names))
}

fn open_drive(drive: char, shown: &Path) -> FsResult<Handle> {
    let name: Vec<u16> = OsStr::new(&format!("\\??\\{drive}:\\")).encode_wide().collect();
    nt_open(None, &name, ACCESS_ATTRIBUTES, SHARE_ALL, FILE_OPEN, OPT_DIRECTORY, shown)
}

fn refuse_link(handle: &Handle, shown: &Path) -> FsResult<()> {
    if handle.stat(shown)?.is_link() {
        return Err(FsError::new(Refusal::Link, shown));
    }
    Ok(())
}

/// Opens `path` without following a link anywhere on the way. The last name
/// itself may be a link: the handle then is the link, and `stat` says so.
pub fn open(path: &Path, access: u32) -> FsResult<Handle> {
    let (drive, names) = split(path)?;
    let mut current = open_drive(drive, path)?;
    let mut shown = PathBuf::from(format!("{drive}:\\"));
    let last = names.len() - 1;
    for (index, name) in names.iter().enumerate() {
        shown.push(OsString::from_wide(name));
        let next = if index == last {
            nt_open(Some(&current), name, access | ACCESS_ATTRIBUTES, SHARE_ALL, FILE_OPEN, 0, &shown)?
        } else {
            let folder =
                nt_open(Some(&current), name, ACCESS_ATTRIBUTES, SHARE_ALL, FILE_OPEN, 0, &shown)?;
            refuse_link(&folder, &shown)?;
            folder
        };
        current = next;
    }
    Ok(current)
}

/// Opens the folder `path`, creating what is missing, and returns the last
/// folder held so nobody can rename it meanwhile. See [`Handle::pin`].
pub fn open_or_create_folder(path: &Path, created: &mut Vec<PathBuf>) -> FsResult<Handle> {
    let (drive, names) = split(path)?;
    let mut current = open_drive(drive, path)?;
    let mut shown = PathBuf::from(format!("{drive}:\\"));
    let last = names.len() - 1;
    for (index, name) in names.iter().enumerate() {
        shown.push(OsString::from_wide(name));
        // Listing access makes the share mode count. Without delete sharing
        // the folder can't be renamed; writing must stay shared, because
        // moving a file in opens the folder for writing.
        let (access, share) = if index == last {
            (ACCESS_ATTRIBUTES | ACCESS_LIST, SHARE_READ | SHARE_WRITE)
        } else {
            (ACCESS_ATTRIBUTES, SHARE_ALL)
        };
        let next = match nt_open(Some(&current), name, access, share, FILE_OPEN, OPT_DIRECTORY, &shown)
        {
            Err(error) if error.refusal == Refusal::Missing => {
                let made = nt_open(
                    Some(&current),
                    name,
                    access,
                    share,
                    FILE_CREATE,
                    OPT_DIRECTORY,
                    &shown,
                )?;
                created.push(shown.clone());
                made
            }
            other => other?,
        };
        refuse_link(&next, &shown)?;
        current = next;
    }
    Ok(current)
}

impl Handle {
    /// Keeps this folder from becoming a link while the answer lives: only an
    /// empty folder can, and this puts a file in it that nobody else can
    /// remove and that disappears by itself.
    pub fn pin(&self, shown: &Path) -> FsResult<Handle> {
        let name = format!(".cyron-{}", crate::leftovers::generate_crypto_nonce(8));
        let wide: Vec<u16> = name.encode_utf16().collect();
        let options = OPT_NON_DIRECTORY | OPT_DELETE_ON_CLOSE;
        let pin = nt_open(Some(self), &wide, ACCESS_DELETE, 0, FILE_CREATE, options, shown)?;
        refuse_link(self, shown)?;
        Ok(pin)
    }

    /// Opens a name inside this folder. A link is opened as itself.
    pub fn child(&self, name: &OsStr, access: u32, shown: &Path) -> FsResult<Handle> {
        let wide: Vec<u16> = name.encode_wide().collect();
        nt_open(Some(self), &wide, access | ACCESS_ATTRIBUTES, SHARE_ALL, FILE_OPEN, 0, shown)
    }

    pub fn stat(&self, shown: &Path) -> FsResult<Stat> {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(self.0, &mut info) } == 0 {
            return Err(FsError::last(shown));
        }
        let join = |high: u32, low: u32| ((high as u64) << 32) | low as u64;
        Ok(Stat {
            volume: info.dwVolumeSerialNumber,
            index: join(info.nFileIndexHigh, info.nFileIndexLow),
            created: join(info.ftCreationTime.dwHighDateTime, info.ftCreationTime.dwLowDateTime),
            size: join(info.nFileSizeHigh, info.nFileSizeLow),
            attributes: info.dwFileAttributes,
            links: info.nNumberOfLinks,
        })
    }

    /// Where Windows says this object really is, with long names.
    pub fn real_path(&self, shown: &Path) -> FsResult<PathBuf> {
        let mut buffer = vec![0u16; 1024];
        loop {
            let length = unsafe {
                GetFinalPathNameByHandleW(self.0, buffer.as_mut_ptr(), buffer.len() as u32, 0)
            } as usize;
            if length == 0 {
                return Err(FsError::last(shown));
            }
            if length < buffer.len() {
                let text = OsString::from_wide(&buffer[..length]);
                let text = text.to_string_lossy();
                return match text.strip_prefix(r"\\?\") {
                    Some(plain) if !plain.starts_with("UNC\\") => Ok(PathBuf::from(plain)),
                    _ => Err(FsError::new(Refusal::Unsupported, shown)),
                };
            }
            buffer.resize(length + 1, 0);
        }
    }

    /// Lists this folder. The handle needs [`ACCESS_LIST`].
    pub fn entries(&self, shown: &Path) -> FsResult<Vec<Entry>> {
        // u64 storage keeps the records 8-byte aligned.
        let mut buffer = vec![0u64; 8192];
        let mut entries = Vec::new();
        let mut class = FileIdBothDirectoryRestartInfo;
        loop {
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    self.0,
                    class,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * 8) as u32,
                )
            };
            if ok == 0 {
                let code = unsafe { GetLastError() } as i32;
                // No more files; an empty volume root reports "not found".
                if code == 18 || code == 2 {
                    return Ok(entries);
                }
                return Err(FsError::os(code, shown));
            }
            class = FileIdBothDirectoryInfo;
            let base = buffer.as_ptr().cast::<u8>();
            let mut offset = 0usize;
            loop {
                // SAFETY: Windows wrote a chain of aligned records in `buffer`.
                let (record, name) = unsafe {
                    let record = &*base.add(offset).cast::<FILE_ID_BOTH_DIR_INFO>();
                    let name = std::slice::from_raw_parts(
                        std::ptr::addr_of!((*base.add(offset).cast::<FILE_ID_BOTH_DIR_INFO>()).FileName)
                            .cast::<u16>(),
                        record.FileNameLength as usize / 2,
                    );
                    (record, OsString::from_wide(name))
                };
                if name != "." && name != ".." {
                    entries.push(Entry {
                        name,
                        size: record.EndOfFile.max(0) as u64,
                        attributes: record.FileAttributes,
                    });
                }
                if record.NextEntryOffset == 0 {
                    break;
                }
                offset += record.NextEntryOffset as usize;
            }
        }
    }

    /// Moves this object into `folder` as `name` on the same drive. Never
    /// replaces anything. The handle needs [`ACCESS_DELETE`].
    pub fn move_into(&self, folder: &Handle, name: &OsStr, shown: &Path) -> FsResult<()> {
        let wide: Vec<u16> = name.encode_wide().collect();
        #[repr(C)]
        struct Header {
            replace: u32,
            root: HANDLE,
            length: u32,
        }
        let name_offset = std::mem::offset_of!(Header, length) + 4;
        let total = (name_offset + wide.len() * 2).max(std::mem::size_of::<Header>());
        let mut buffer = vec![0u64; total.div_ceil(8) + 1];
        // SAFETY: the buffer is aligned and large enough for header and name.
        unsafe {
            let header = buffer.as_mut_ptr().cast::<Header>();
            (*header).replace = 0;
            (*header).root = folder.0;
            (*header).length = (wide.len() * 2) as u32;
            std::ptr::copy_nonoverlapping(
                wide.as_ptr(),
                buffer.as_mut_ptr().cast::<u8>().add(name_offset).cast::<u16>(),
                wide.len(),
            );
        }
        let mut block = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtSetInformationFile(
                self.0,
                &mut block,
                buffer.as_ptr().cast(),
                total as u32,
                FILE_RENAME_INFORMATION_CLASS,
            )
        };
        if status < 0 {
            return Err(FsError::os(unsafe { RtlNtStatusToDosError(status) } as i32, shown));
        }
        Ok(())
    }

    /// Deletes this file, link or empty folder. The handle needs
    /// [`ACCESS_DELETE`]. A link is removed, never what it points at.
    pub fn delete(self, shown: &Path) -> FsResult<()> {
        let flags: u32 = 1 | 2 | 16; // delete now, even when marked read-only
        let ok = unsafe {
            SetFileInformationByHandle(
                self.0,
                FileDispositionInfoEx,
                std::ptr::addr_of!(flags).cast(),
                4,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let code = unsafe { GetLastError() } as i32;
        // Older or non-NTFS drives don't know the extended form.
        if matches!(code, 1 | 50 | 87) {
            let delete: u8 = 1;
            let ok = unsafe {
                SetFileInformationByHandle(
                    self.0,
                    FileDispositionInfo,
                    std::ptr::addr_of!(delete).cast(),
                    1,
                )
            };
            return if ok != 0 { Ok(()) } else { Err(FsError::last(shown)) };
        }
        Err(FsError::os(code, shown))
    }
}

/* ------------------------------------------------------------------ copies */

/// Copies one file with its streams, times and (when `security` is set) its
/// owner and permissions into `folder`. Used only between drives. On failure
/// the partial copy is removed.
pub fn copy_file_into(
    source: &Handle,
    folder: &Handle,
    name: &OsStr,
    security: bool,
    shown: &Path,
) -> FsResult<()> {
    let wide: Vec<u16> = name.encode_wide().collect();
    let mut access = ACCESS_DELETE
        | READ_CONTROL
        | ACCESS_WRITE_DATA
        | ACCESS_APPEND
        | ACCESS_WRITE_EA
        | ACCESS_WRITE_ATTRIBUTES
        | ACCESS_ATTRIBUTES;
    if security {
        access |= WRITE_DAC | WRITE_OWNER;
    }
    let target = nt_open(Some(folder), &wide, access, 0, FILE_CREATE, OPT_NON_DIRECTORY, shown)?;
    let result = copy_streams(source, &target, security, shown)
        .and_then(|()| copy_times(source, &target, shown))
        .and_then(|()| {
            if unsafe { FlushFileBuffers(target.0) } == 0 {
                Err(FsError::last(shown))
            } else {
                Ok(())
            }
        });
    if result.is_err() {
        let _ = target.delete(shown);
    }
    result
}

fn copy_streams(source: &Handle, target: &Handle, security: bool, shown: &Path) -> FsResult<()> {
    let mut buffer = vec![0u8; 256 * 1024];
    let mut read_context = null_mut();
    let mut write_context = null_mut();
    let security = security as i32;
    let result = loop {
        let mut read = 0u32;
        let ok = unsafe {
            BackupRead(
                source.0,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut read,
                0,
                security,
                &mut read_context,
            )
        };
        if ok == 0 {
            break Err(FsError::last(shown));
        }
        if read == 0 {
            break Ok(());
        }
        let mut done = 0u32;
        while done < read {
            let mut written = 0u32;
            let ok = unsafe {
                BackupWrite(
                    target.0,
                    buffer.as_ptr().add(done as usize),
                    read - done,
                    &mut written,
                    0,
                    security,
                    &mut write_context,
                )
            };
            if ok == 0 || written == 0 {
                break;
            }
            done += written;
        }
        if done < read {
            break Err(FsError::last(shown));
        }
    };
    // Release the contexts Windows allocated for both sides.
    unsafe {
        let mut ignored = 0u32;
        BackupRead(source.0, null_mut(), 0, &mut ignored, 1, 0, &mut read_context);
        BackupWrite(target.0, null(), 0, &mut ignored, 1, 0, &mut write_context);
    }
    result
}

fn copy_times(source: &Handle, target: &Handle, shown: &Path) -> FsResult<()> {
    use windows_sys::Win32::Storage::FileSystem::{FileBasicInfo, FILE_BASIC_INFO};
    let mut info: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<FILE_BASIC_INFO>() as u32;
    let ok = unsafe {
        GetFileInformationByHandleEx(
            source.0,
            FileBasicInfo,
            std::ptr::addr_of_mut!(info).cast(),
            size,
        ) != 0
            && SetFileInformationByHandle(
                target.0,
                FileBasicInfo,
                std::ptr::addr_of!(info).cast(),
                size,
            ) != 0
    };
    if ok {
        Ok(())
    } else {
        Err(FsError::last(shown))
    }
}

/// Access a source handle needs for [`copy_file_into`] plus deleting it after.
pub fn copy_access() -> u32 {
    ACCESS_DELETE | READ_CONTROL | ACCESS_LIST | ACCESS_READ_EA | ACCESS_ATTRIBUTES
}

/* ------------------------------------------------------------------ probes */

/// What a look through a folder found, without changing anything.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Survey {
    pub files: u64,
    pub bytes: u64,
    /// Something inside couldn't be read, so the figures are a minimum.
    pub unreadable: bool,
    /// This process may not remove at least one thing in it.
    pub needs_permission: bool,
    /// The look stopped early because the folder is very large.
    pub partial: bool,
}

const SURVEY_LIMIT: u64 = 200_000;
const MAX_DEPTH: usize = 128;

/// Measures `path` and checks whether this process could remove it. Links are
/// counted as nothing and never followed.
pub fn survey(path: &Path) -> FsResult<Survey> {
    let mut found = Survey::default();
    let handle = match open(path, ACCESS_DELETE | ACCESS_LIST) {
        Ok(handle) => handle,
        Err(error) if error.refusal == Refusal::Denied => {
            found.needs_permission = true;
            match open(path, ACCESS_LIST) {
                Ok(handle) => handle,
                Err(error) if error.refusal == Refusal::Denied => {
                    found.unreadable = true;
                    return Ok(found);
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) if error.refusal == Refusal::InUse => open(path, ACCESS_LIST)?,
        Err(error) => return Err(error),
    };
    let stat = handle.stat(path)?;
    if stat.is_link() {
        return Err(FsError::new(Refusal::Link, path));
    }
    if !stat.is_dir() {
        found.files = 1;
        found.bytes = stat.size;
        return Ok(found);
    }
    let mut visited = 0u64;
    survey_folder(&handle, path, 0, &mut visited, &mut found);
    Ok(found)
}

fn survey_folder(folder: &Handle, shown: &Path, depth: usize, visited: &mut u64, found: &mut Survey) {
    let entries = match folder.entries(shown) {
        Ok(entries) => entries,
        Err(_) => {
            found.unreadable = true;
            return;
        }
    };
    for entry in entries {
        *visited += 1;
        if *visited > SURVEY_LIMIT || depth > MAX_DEPTH {
            found.partial = true;
            return;
        }
        let path = shown.join(&entry.name);
        let is_folder = entry.is_dir() && !entry.is_link();
        if !entry.is_dir() && !entry.is_link() {
            found.files += 1;
            found.bytes = found.bytes.saturating_add(entry.size);
        }
        // Checking one denied item is enough; keep measuring after that.
        let mut opened = None;
        if !found.needs_permission {
            let access = ACCESS_DELETE | if is_folder { ACCESS_LIST } else { 0 };
            match folder.child(&entry.name, access, &path) {
                Ok(handle) => opened = Some(handle),
                Err(error) if error.refusal == Refusal::Denied => found.needs_permission = true,
                Err(_) => {}
            }
        }
        if is_folder {
            let handle = match opened {
                Some(handle) => Some(handle),
                None => folder.child(&entry.name, ACCESS_LIST, &path).ok(),
            };
            match handle {
                Some(handle) => survey_folder(&handle, &path, depth + 1, visited, found),
                None => found.unreadable = true,
            }
        }
    }
}

/* ------------------------------------------------------------------ rights */

/// Lets this thread act on files whatever their owner or permissions, the way
/// backup programs do. Only an elevated process gets it; elsewhere `acquire`
/// returns `None` and nothing changes. Ends when dropped.
pub struct BackupRights {
    // Impersonation belongs to one thread, so this must not move to another.
    _thread: std::marker::PhantomData<*const ()>,
}

impl BackupRights {
    pub fn acquire() -> Option<Self> {
        unsafe {
            if ImpersonateSelf(SecurityImpersonation) == 0 {
                return None;
            }
            let rights = Self { _thread: std::marker::PhantomData };
            let mut token: HANDLE = null_mut();
            if OpenThreadToken(
                GetCurrentThread(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                1,
                &mut token,
            ) == 0
            {
                return None;
            }
            let token = Handle(token);
            for name in ["SeBackupPrivilege", "SeRestorePrivilege"] {
                let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
                let mut luid: LUID = std::mem::zeroed();
                if LookupPrivilegeValueW(null(), wide.as_ptr(), &mut luid) == 0 {
                    return None;
                }
                let wanted = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
                };
                // Success with ERROR_NOT_ALL_ASSIGNED means the account lacks it.
                if AdjustTokenPrivileges(token.0, 0, &wanted, 0, null_mut(), null_mut()) == 0
                    || GetLastError() != 0
                {
                    return None;
                }
            }
            Some(rights)
        }
    }
}

impl Drop for BackupRights {
    fn drop(&mut self) {
        // Without this the thread would keep the extra rights, so there is no
        // safe way to carry on if Windows can't take them back.
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort();
        }
    }
}

/* ------------------------------------------------------------------ delete */

/// Deletes `name` inside `folder` for good. Links are removed as links; what
/// they point at is never opened. Returns how many files went.
pub fn delete_tree(folder: &Handle, name: &OsStr, shown: &Path) -> FsResult<u64> {
    fn walk(handle: Handle, shown: &Path, depth: usize) -> FsResult<u64> {
        let stat = handle.stat(shown)?;
        let mut gone = 0;
        if stat.is_dir() && !stat.is_link() {
            if depth > MAX_DEPTH {
                return Err(FsError::new(Refusal::Unsupported, shown));
            }
            for entry in handle.entries(shown)? {
                let path = shown.join(&entry.name);
                let list = if entry.is_dir() && !entry.is_link() { ACCESS_LIST } else { 0 };
                let child = handle.child(&entry.name, ACCESS_DELETE | list, &path)?;
                gone += walk(child, &path, depth + 1)?;
            }
        } else {
            gone = 1;
        }
        handle.delete(shown)?;
        Ok(gone)
    }
    // Listing a file handle needs read access too, so only ask when it's a folder.
    let probe = folder.child(name, 0, shown)?.stat(shown)?;
    let list = if probe.is_dir() && !probe.is_link() { ACCESS_LIST } else { 0 };
    walk(folder.child(name, ACCESS_DELETE | list, shown)?, shown, 0)
}
