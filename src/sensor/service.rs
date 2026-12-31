//! The elevated side: answers each connection with the temperature.

use super::chip::{Chip, with_access};
use super::{NAME, PIPE};
use std::sync::atomic::{AtomicPtr, Ordering};
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_OUTBOUND, WriteFile,
};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Services::*;
use windows::core::{HSTRING, PWSTR, w};

static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Entry point of the service process. Returns at once when started by hand.
pub fn serve() {
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    unsafe { _ = StartServiceCtrlDispatcherW(table.as_ptr()) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn report(state: SERVICE_STATUS_CURRENT_STATE) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP } else { 0 },
        ..Default::default()
    };
    unsafe { _ = SetServiceStatus(SERVICE_STATUS_HANDLE(STATUS.load(Ordering::Relaxed)), &status) };
}

unsafe extern "system" fn control(code: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    if code == SERVICE_CONTROL_STOP {
        report(SERVICE_STOPPED);
        // Nothing to save, and the main thread may be waiting on the pipe.
        std::process::exit(0);
    }
    0
}

unsafe extern "system" fn main(_: u32, _: *mut PWSTR) {
    let Ok(handle) = (unsafe { RegisterServiceCtrlHandlerExW(&HSTRING::from(NAME), Some(control), None) }) else { return };
    STATUS.store(handle.0, Ordering::Relaxed);
    report(SERVICE_RUNNING);
    answer();
    report(SERVICE_STOPPED);
}

fn answer() -> Option<()> {
    // The system owns it; people signed in to this PC may only read.
    let pipe = with_access(w!("D:P(A;;GA;;;SY)(A;;GR;;;IU)"), |access| {
        let pipe = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(PIPE),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                16,
                0,
                0,
                Some(access),
            )
        };
        (!pipe.is_invalid()).then_some(pipe)
    })?;
    let mut chip = None;
    loop {
        unsafe {
            if let Err(e) = ConnectNamedPipe(pipe, None)
                && e.code() != ERROR_PIPE_CONNECTED.to_hresult()
            {
                return None;
            }
            // Opened on demand: the driver may start later or be replaced by an update.
            if chip.is_none() {
                chip = Chip::open();
            }
            let value = chip.as_ref().and_then(Chip::read);
            if value.is_none() {
                chip = None;
            }
            send(pipe, value.unwrap_or(f32::NAN));
            _ = DisconnectNamedPipe(pipe);
        }
    }
}

unsafe fn send(pipe: HANDLE, value: f32) {
    unsafe {
        _ = WriteFile(pipe, Some(&value.to_le_bytes()), None, None);
        // Disconnecting drops what the client has not read yet.
        _ = FlushFileBuffers(pipe);
    }
}
