//! One Cyron window per user session.
//!
//! The first launch owns a named pipe. A later launch (for example a second
//! "Analyze with Cyron" shell verb) writes its command line into that pipe and
//! exits, and the running window navigates instead of a new one opening. The
//! pipe instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so creating
//! it is also the lock: two simultaneous launches cannot both become primary.
//!
//! A forwarded command line only ever selects a view. It cannot start a
//! destructive action; those still need a server-held plan and a confirmation.

use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_WRITE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING,
    PIPE_ACCESS_INBOUND,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

/// Largest command line a second launch may forward.
const MAX_MESSAGE: usize = 64 * 1024;

pub enum Launch {
    /// This process owns the window. Call [`Primary::listen`] once the UI runs.
    Primary(Primary),
    /// Another window received this launch's arguments; exit now.
    Forwarded,
}

pub struct Primary {
    pipe: isize,
}

// The handle is only used by the listener thread after `listen` moves it there.
unsafe impl Send for Primary {}

fn pipe_name() -> Vec<u16> {
    let mut session = 0u32;
    // SAFETY: plain out-parameter call for the current process.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    let user = std::env::var("USERNAME").unwrap_or_default();
    let user: String = user
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(32)
        .collect();
    format!(r"\\.\pipe\dev.cyron.uninstaller.{session}.{user}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// Becomes the primary instance, or forwards `args` to the one that exists.
/// When forwarding fails (the other window is hung or belongs to an elevated
/// session this one cannot write to) this launch opens its own window rather
/// than silently doing nothing.
pub fn acquire(args: &[String]) -> Launch {
    let name = pipe_name();
    // SAFETY: `name` is NUL-terminated and outlives the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            MAX_MESSAGE as u32,
            0,
            null_mut(),
        )
    };
    if pipe != INVALID_HANDLE_VALUE {
        return Launch::Primary(Primary { pipe: pipe as isize });
    }
    if forward(&name, args) {
        Launch::Forwarded
    } else {
        Launch::Primary(Primary { pipe: 0 })
    }
}

fn forward(name: &[u16], args: &[String]) -> bool {
    let Ok(message) = serde_json::to_vec(args) else {
        return false;
    };
    if message.len() > MAX_MESSAGE {
        return false;
    }
    for _ in 0..3 {
        // SAFETY: `name` is NUL-terminated; the handle is closed below.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: reads this thread's last error.
            if unsafe { GetLastError() } == ERROR_PIPE_BUSY {
                // SAFETY: `name` is NUL-terminated.
                unsafe { WaitNamedPipeW(name.as_ptr(), 2_000) };
                continue;
            }
            return false;
        }
        let mut written = 0u32;
        // SAFETY: the buffer and handle are valid for the duration of the call.
        let ok = unsafe {
            WriteFile(
                handle,
                message.as_ptr(),
                message.len() as u32,
                &mut written,
                null_mut(),
            )
        };
        // SAFETY: closes the handle opened above.
        unsafe { CloseHandle(handle) };
        return ok != 0 && written as usize == message.len();
    }
    false
}

impl Primary {
    /// Serves later launches on a background thread. `on_launch` receives each
    /// forwarded command line, in arrival order.
    pub fn listen(self, on_launch: impl Fn(Vec<String>) + Send + 'static) {
        if self.pipe == 0 {
            return;
        }
        let pipe = self.pipe as *mut c_void as isize;
        let _ = std::thread::Builder::new()
            .name("cyron-instance".into())
            .spawn(move || serve(pipe, on_launch));
    }
}

fn serve(pipe: isize, on_launch: impl Fn(Vec<String>)) {
    let handle = pipe as *mut c_void;
    let mut buffer = vec![0u8; MAX_MESSAGE];
    loop {
        // SAFETY: `handle` is the pipe this process created and never closes.
        let connected = unsafe { ConnectNamedPipe(handle, null_mut()) } != 0
            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if connected {
            let mut message = Vec::new();
            loop {
                let mut read = 0u32;
                // SAFETY: reads into `buffer`, bounded by its length.
                let ok = unsafe {
                    ReadFile(
                        handle,
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                        &mut read,
                        null_mut(),
                    )
                };
                if read > 0 {
                    message.extend_from_slice(&buffer[..read as usize]);
                }
                if ok == 0 || read == 0 || message.len() > MAX_MESSAGE {
                    break;
                }
            }
            if message.len() <= MAX_MESSAGE {
                if let Ok(args) = serde_json::from_slice::<Vec<String>>(&message) {
                    on_launch(args);
                }
            }
        }
        // SAFETY: resets the same instance for the next launch, so the pipe
        // name is never free for another process to claim.
        unsafe { DisconnectNamedPipe(handle) };
    }
}
