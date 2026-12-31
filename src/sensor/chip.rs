//! Reads the processor's thermal registers through PawnIO.

use std::arch::x86_64::__cpuid;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{PCWSTR, w};

pub const DEVICE: &str = r"\\.\GLOBALROOT\Device\PawnIO";
const LOAD: u32 = control_code(0x821);
const EXECUTE: u32 = control_code(0x841);

const fn control_code(function: u32) -> u32 {
    41394 << 16 | function << 2
}

/// AMD: current temperature, on the system management network.
const THM_TCON_CUR_TMP: u64 = 0x59800;
/// Intel model-specific registers.
const THERM_STATUS: u64 = 0x19c;
const TEMPERATURE_TARGET: u64 = 0x1a2;
const PACKAGE_THERM_STATUS: u64 = 0x1b1;

enum Kind {
    Amd { offset: f32 },
    Intel { status: u64 },
}

pub struct Chip {
    driver: File,
    kind: Kind,
    /// Shared with other monitors, because the AMD access takes two steps.
    bus: Option<HANDLE>,
}

impl Chip {
    /// Fails while the driver is not running or the processor is not supported.
    pub fn open() -> Option<Chip> {
        let vendor = __cpuid(0);
        let (module, kind): (&[u8], Kind) = match &vendor.ebx.to_le_bytes() {
            b"Auth" => (include_bytes!("../../assets/pawnio/AMDFamily17.bin"), Kind::Amd { offset: amd_offset(&brand()) }),
            b"Genu" => {
                let package = vendor.eax >= 6 && __cpuid(6).eax & 1 << 6 != 0;
                let status = if package { PACKAGE_THERM_STATUS } else { THERM_STATUS };
                (include_bytes!("../../assets/pawnio/IntelMSR.bin"), Kind::Intel { status })
            }
            _ => return None,
        };
        let driver = File::options().read(true).write(true).open(DEVICE).ok()?;
        control(&driver, LOAD, module, &mut [])?;
        let bus = matches!(kind, Kind::Amd { .. }).then(bus_lock).flatten();
        Some(Chip { driver, kind, bus })
    }

    pub fn read(&self) -> Option<f32> {
        let celsius = match self.kind {
            Kind::Amd { offset } => {
                if let Some(bus) = self.bus {
                    let state = unsafe { WaitForSingleObject(bus, 200) };
                    if state != WAIT_OBJECT_0 && state != WAIT_ABANDONED {
                        return None;
                    }
                }
                let raw = self.call("ioctl_read_smn", THM_TCON_CUR_TMP);
                if let Some(bus) = self.bus {
                    unsafe { _ = ReleaseMutex(bus) };
                }
                amd(raw? as u32) - offset
            }
            Kind::Intel { status } => {
                intel(self.call("ioctl_read_msr", status)?, self.call("ioctl_read_msr", TEMPERATURE_TARGET))?
            }
        };
        plausible(celsius)
    }

    fn call(&self, function: &str, argument: u64) -> Option<u64> {
        // A 32 byte name followed by 64-bit arguments.
        let mut input = [0; 40];
        input[..function.len()].copy_from_slice(function.as_bytes());
        input[32..].copy_from_slice(&argument.to_le_bytes());
        let mut output = [0; 8];
        (control(&self.driver, EXECUTE, &input, &mut output)? == 8).then(|| u64::from_le_bytes(output))
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        if let Some(bus) = self.bus {
            unsafe { _ = CloseHandle(bus) };
        }
    }
}

fn control(driver: &File, code: u32, input: &[u8], output: &mut [u8]) -> Option<u32> {
    let mut written = 0;
    unsafe {
        DeviceIoControl(
            HANDLE(driver.as_raw_handle()),
            code,
            Some(input.as_ptr() as _),
            input.len() as u32,
            Some(output.as_mut_ptr() as _),
            output.len() as u32,
            Some(&mut written),
            None,
        )
    }
    .ok()?;
    Some(written)
}

/// The lock that hardware monitors agree on. Open to everyone, or the first program
/// to create it would shut out the rest.
fn bus_lock() -> Option<HANDLE> {
    with_access(w!("D:(A;;GA;;;WD)"), |a| unsafe { CreateMutexW(Some(a), false, w!("Global\\Access_PCI")) }.ok())
}

/// Runs `f` with security attributes parsed from their text form.
pub fn with_access<T>(sddl: PCWSTR, f: impl FnOnce(&SECURITY_ATTRIBUTES) -> Option<T>) -> Option<T> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &mut descriptor, None).ok()?;
        let result = f(&SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        });
        LocalFree(Some(HLOCAL(descriptor.0)));
        result
    }
}

pub fn plausible(celsius: f32) -> Option<f32> {
    (celsius > 0.0 && celsius < 130.0).then_some(celsius)
}

fn amd(raw: u32) -> f32 {
    // Either flag selects the range that starts at -49.
    let shifted = raw & 0x80000 != 0 || raw & 0x30000 == 0x30000;
    (raw >> 21) as f32 * 0.125 - if shifted { 49.0 } else { 0.0 }
}

/// Early Ryzen models report more than the real value to drive their fans harder.
fn amd_offset(brand: &str) -> f32 {
    let has = |names: &[&str]| names.iter().any(|n| brand.contains(n));
    if has(&["Threadripper 19", "Threadripper 29"]) {
        27.0
    } else if has(&["Ryzen 5 1600X", "Ryzen 7 1700X", "Ryzen 7 1800X"]) {
        20.0
    } else if has(&["Ryzen 7 2700X"]) {
        10.0
    } else {
        0.0
    }
}

/// Intel reports degrees below its limit.
fn intel(status: u64, target: Option<u64>) -> Option<f32> {
    let valid = status & 1 << 31 != 0 || status >> 16 & 0x7f != 0;
    let limit = target.map(|t| t >> 16 & 0xff).filter(|t| *t > 0).unwrap_or(100);
    valid.then_some(limit as f32 - (status >> 16 & 0x7f) as f32)
}

fn brand() -> String {
    let mut text = Vec::new();
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for leaf in 0x8000_0002..=0x8000_0004 {
            let r = __cpuid(leaf);
            text.extend([r.eax, r.ebx, r.ecx, r.edx].into_iter().flat_map(u32::to_le_bytes));
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_registers_decode_in_both_ranges() {
        assert_eq!(amd(400 << 21), 50.0);
        assert_eq!(amd(800 << 21 | 0x80000), 51.0);
        assert_eq!(amd(800 << 21 | 0x30000), 51.0);
        assert_eq!(amd(400 << 21 | 0x10000), 50.0);
    }

    #[test]
    fn early_ryzen_offsets_do_not_affect_other_models() {
        assert_eq!(amd_offset("AMD Ryzen 7 2700X Eight-Core Processor"), 10.0);
        assert_eq!(amd_offset("AMD Ryzen Threadripper 1950X 16-Core Processor"), 27.0);
        assert_eq!(amd_offset("AMD Ryzen 5 5600X 6-Core Processor"), 0.0);
    }

    #[test]
    fn intel_counts_down_from_its_limit() {
        assert_eq!(intel(1 << 31 | 40 << 16, Some(105 << 16)), Some(65.0));
        assert_eq!(intel(1 << 31 | 40 << 16, None), Some(60.0));
        assert_eq!(intel(0, Some(100 << 16)), None);
    }

    #[test]
    fn control_codes_match_the_driver() {
        assert_eq!([LOAD, EXECUTE], [0xa1b22084, 0xa1b22104]);
    }
}
