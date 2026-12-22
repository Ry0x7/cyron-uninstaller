//! A Windows service that does nothing but run and keep a file open, for the
//! leftover cleanup tests. Its name is the first argument, the file the second.

use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerW, SetServiceStatus, StartServiceCtrlDispatcherW, SERVICE_STATUS,
    SERVICE_STATUS_HANDLE, SERVICE_TABLE_ENTRYW,
};

static STOP: OnceLock<Sender<()>> = OnceLock::new();

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

unsafe extern "system" fn on_control(control: u32) {
    if control == 1 {
        if let Some(stop) = STOP.get() {
            let _ = stop.send(());
        }
    }
}

fn report(handle: SERVICE_STATUS_HANDLE, state: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: 0x10,
        dwCurrentState: state,
        dwControlsAccepted: 1,
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 5_000,
    };
    unsafe { SetServiceStatus(handle, &status) };
}

unsafe extern "system" fn service_main(_: u32, _: *mut *mut u16) {
    let args: Vec<String> = std::env::args().collect();
    let (stop, stopped) = channel();
    let _ = STOP.set(stop);
    let handle = RegisterServiceCtrlHandlerW(wide(&args[1]).as_ptr(), Some(on_control));
    let _file = std::fs::OpenOptions::new().read(true).share_mode(0).open(&args[2]);
    report(handle, 4);
    let _ = stopped.recv();
    report(handle, 1);
}

fn main() {
    let mut name = wide(&std::env::args().nth(1).unwrap_or_default());
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
}
