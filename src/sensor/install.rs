//! Sets the sensor up and removes it. `enable` and `remove` run in an elevated copy of
//! Voltray that `setup` starts, so Windows asks for permission once.

use super::NAME;
use super::chip::DEVICE;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath,
    ShellExecuteExW,
};
use windows::core::{HSTRING, PCWSTR, w};

const DRIVER_URL: PCWSTR = w!("https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe");
/// Pinned, so nothing but this exact release can run elevated.
const DRIVER_SHA256: &str = "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032";
const REBOOT_REQUIRED: i32 = 3010;

/// A step that failed. The number is shown to the user.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    Files = 1,
    Download = 2,
    Untrusted = 3,
    Driver = 4,
    Service = 5,
}

pub fn installed() -> bool {
    unsafe {
        let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return false };
        let service = OpenServiceW(manager, &HSTRING::from(NAME), SERVICE_QUERY_STATUS);
        if let Ok(service) = service {
            _ = CloseServiceHandle(service);
        }
        _ = CloseServiceHandle(manager);
        service.is_ok()
    }
}

/// Asks for elevation, waits until the change is done and returns its exit code.
/// Nothing when the person declined.
pub fn setup(enable: bool) -> Option<u32> {
    let exe = HSTRING::from(std::env::current_exe().ok()?.as_path());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: if enable { w!("--sensor-enable") } else { w!("--sensor-remove") },
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).ok()?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        _ = GetExitCodeProcess(info.hProcess, &mut code);
        _ = CloseHandle(info.hProcess);
        Some(code)
    }
}

/// Only administrators can write there, so nobody else can replace what runs elevated.
fn folder() -> Option<PathBuf> {
    // Not from the environment, which the person's own programs can change.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as _));
        Some(PathBuf::from(folder?).join("Voltray"))
    }
}

pub fn enable() -> Result<(), Failure> {
    let folder = folder().ok_or(Failure::Files)?;
    std::fs::create_dir_all(&folder).map_err(|_| Failure::Files)?;
    if !driver_running() {
        install_driver(&folder)?;
    }
    delete_service();
    let exe = folder.join("voltray-sensor.exe");
    std::env::current_exe().and_then(|me| std::fs::copy(me, &exe)).map_err(|_| Failure::Files)?;
    create_service(&exe).map_err(|_| Failure::Service)
}

/// Asks for the device itself: a removed driver stays listed as a service until a restart.
fn driver_running() -> bool {
    std::fs::File::open(DEVICE).is_ok()
}

fn install_driver(folder: &Path) -> Result<(), Failure> {
    let setup = driver_setup(folder);
    let target = HSTRING::from(setup.as_path());
    unsafe { URLDownloadToFileW(None, DRIVER_URL, &target, 0, None) }.map_err(|_| Failure::Download)?;
    let trusted = std::fs::read(&setup).is_ok_and(|bytes| sha256(&bytes) == DRIVER_SHA256);
    if !trusted {
        _ = std::fs::remove_file(&setup);
        return Err(Failure::Untrusted);
    }
    match Command::new(&setup).args(["-install", "-silent"]).status().ok().and_then(|s| s.code()) {
        Some(0 | REBOOT_REQUIRED) => Ok(()),
        _ => {
            _ = std::fs::remove_file(&setup);
            Err(Failure::Driver)
        }
    }
}

/// Kept after installing: it removes the driver later, and its presence records that
/// Voltray installed it. A driver that was already there stays.
fn driver_setup(folder: &Path) -> PathBuf {
    folder.join("PawnIO_setup.exe")
}

pub fn remove() -> Result<(), Failure> {
    delete_service();
    let folder = folder().ok_or(Failure::Files)?;
    let setup = driver_setup(&folder);
    let mut result = Ok(());
    if setup.exists() {
        let code = Command::new(&setup).args(["-uninstall", "-silent"]).status().ok().and_then(|s| s.code());
        if !matches!(code, Some(0 | REBOOT_REQUIRED)) {
            result = Err(Failure::Driver);
        }
    }
    for file in [folder.join("voltray-sensor.exe"), setup] {
        if result.is_ok() && file.exists() {
            result = std::fs::remove_file(file).map_err(|_| Failure::Files);
        }
    }
    // Only succeeds when empty.
    _ = std::fs::remove_dir(folder);
    result
}

fn create_service(exe: &Path) -> windows::core::Result<()> {
    let command = HSTRING::from(format!("\"{}\" --sensor", exe.display()));
    unsafe {
        let manager = OpenSCManagerW(None, None, SC_MANAGER_CREATE_SERVICE)?;
        let service = CreateServiceW(
            manager,
            &HSTRING::from(NAME),
            w!("Voltray processor temperature"),
            SERVICE_START,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            &command,
            None,
            None,
            None,
            None,
            None,
        );
        let result = service.and_then(|service| {
            let started = StartServiceW(service, None);
            _ = CloseServiceHandle(service);
            started
        });
        _ = CloseServiceHandle(manager);
        result
    }
}

/// Stops the service and waits until its file can be replaced.
fn delete_service() {
    unsafe {
        let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return };
        let access = SERVICE_STOP | SERVICE_QUERY_STATUS | windows::Win32::Storage::FileSystem::DELETE.0;
        if let Ok(service) = OpenServiceW(manager, &HSTRING::from(NAME), access) {
            let mut status = SERVICE_STATUS::default();
            _ = ControlService(service, SERVICE_CONTROL_STOP, &mut status);
            for _ in 0..50 {
                if QueryServiceStatus(service, &mut status).is_err() || status.dwCurrentState == SERVICE_STOPPED {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            _ = DeleteService(service);
            _ = CloseServiceHandle(service);
            // The process outlives its last status by a moment.
            std::thread::sleep(Duration::from_millis(300));
        }
        _ = CloseServiceHandle(manager);
    }
}

fn sha256(data: &[u8]) -> String {
    let mut hash = [0; 32];
    unsafe { _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_the_published_format() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
