//! Running programs, their display names and disk space.

use super::{Disk, Process, load::ticks};
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::core::{HSTRING, PWSTR, w};

const TOP: usize = 4;

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { _ = CloseHandle(self.0) };
    }
}

/// Executable path of a process, when it may be inspected.
fn path(process: &Owned) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn inspect(pid: u32) -> Option<Owned> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Owned)
}

pub fn path_of(pid: u32) -> Option<String> {
    path(&inspect(pid)?)
}

/// Caches the names programs give themselves, such as "Google Chrome".
#[derive(Default)]
pub struct Names(HashMap<String, String>);

impl Names {
    pub fn of(&mut self, path: &str) -> String {
        if let Some(name) = self.0.get(path) {
            return name.clone();
        }
        let name = description(path).unwrap_or_else(|| stem(path));
        self.0.insert(path.to_string(), name.clone());
        name
    }
}

fn stem(path: &str) -> String {
    let file = path.rsplit('\\').next().unwrap_or(path);
    match file.len().checked_sub(4) {
        Some(at) if file.is_char_boundary(at) && file[at..].eq_ignore_ascii_case(".exe") => file[..at].to_string(),
        _ => file.to_string(),
    }
}

fn description(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr() as _).ok()?;
        let mut value = std::ptr::null_mut();
        let mut len = 0;
        if !VerQueryValueW(data.as_ptr() as _, w!(r"\VarFileInfo\Translation"), &mut value, &mut len).as_bool() || len < 4 {
            return None;
        }
        let language = std::ptr::read_unaligned(value as *const [u16; 2]);
        let key = format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", language[0], language[1]);
        if !VerQueryValueW(data.as_ptr() as _, &HSTRING::from(key), &mut value, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(value as *const u16, len as usize));
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_string())
    }
}

/// CPU time per process between two samples, grouped by program.
#[derive(Default)]
pub struct Processes {
    before: HashMap<u32, u64>,
    at: Option<Instant>,
    pub samples: u32,
}

impl Processes {
    pub fn sample(&mut self, names: &mut Names) -> Vec<Process> {
        self.samples = self.samples.saturating_add(1);
        let elapsed = self.at.replace(Instant::now()).map(|t| t.elapsed().as_secs_f64() * 1e7);
        let mut now = HashMap::new();
        let mut programs: HashMap<String, (u64, u64)> = HashMap::new();
        for pid in pids() {
            let Some(process) = inspect(pid) else { continue };
            let (mut a, mut b, mut kernel, mut user) = Default::default();
            if unsafe { GetProcessTimes(process.0, &mut a, &mut b, &mut kernel, &mut user) }.is_err() {
                continue;
            }
            let time = ticks(kernel) + ticks(user);
            now.insert(pid, time);
            let Some(path) = path(&process) else { continue };
            let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            unsafe { _ = GetProcessMemoryInfo(process.0, &mut memory as *mut _ as _, size) };
            let entry = programs.entry(path).or_default();
            entry.0 += self.before.get(&pid).map_or(0, |before| time.saturating_sub(*before));
            entry.1 += memory.PrivateUsage as u64;
        }
        self.before = now;
        let Some(elapsed) = elapsed else { return vec![] };
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let mut programs: Vec<_> = programs.into_iter().collect();
        programs.sort_by_key(|p| std::cmp::Reverse(p.1));
        programs
            .into_iter()
            .take(TOP)
            .map(|(path, (time, memory))| Process {
                name: names.of(&path),
                cpu: (time as f64 * 100.0 / elapsed / cores) as f32,
                memory,
            })
            .collect()
    }
}

fn pids() -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Owned) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut next = Process32FirstW(snapshot.0, &mut entry);
        while next.is_ok() {
            // 0 is the idle process.
            if entry.th32ProcessID != 0 {
                out.push(entry.th32ProcessID);
            }
            next = Process32NextW(snapshot.0, &mut entry);
        }
    }
    out
}

pub fn disks() -> Vec<Disk> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask >> i & 1 == 1)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let root = HSTRING::from(format!("{letter}:\\"));
            let mut label = [0u16; 64];
            let (mut free, mut total) = (0, 0);
            unsafe {
                if GetDriveTypeW(&root) != FIXED {
                    return None;
                }
                _ = GetVolumeInformationW(&root, Some(&mut label), None, None, None, None);
                GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)).ok()?;
            }
            let end = label.iter().position(|c| *c == 0).unwrap_or(label.len());
            Some(Disk { letter, label: String::from_utf16_lossy(&label[..end]), free, total })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_the_file_name() {
        assert_eq!(stem(r"C:\Games\Juego.EXE"), "Juego");
        assert_eq!(stem("ñ"), "ñ");
        assert_eq!(stem(""), "");
    }
}
