//! Brightness of external monitors over DDC/CI, on its own thread: every message to a
//! monitor takes about 60 ms.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{HANDLE, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::core::BOOL;

/// Luminance in the monitor command set.
const BRIGHTNESS: u8 = 0x10;
/// Monitors drop messages now and then.
const ATTEMPTS: usize = 3;
/// Time a monitor gets to apply a level before it is asked for it.
const SETTLE: Duration = Duration::from_millis(800);

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: String,
    /// Model, or empty when Windows does not know it.
    pub name: String,
    /// Nothing when the monitor does not answer.
    pub level: Option<u8>,
    /// It took a level but reports another one: it either misreports it or has it locked.
    pub unconfirmed: bool,
}

pub enum Order {
    Read,
    Set(String, u8),
}

struct Monitor {
    handle: HANDLE,
    screen: Screen,
    max: u32,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        unsafe { _ = DestroyPhysicalMonitor(self.handle) };
    }
}

/// Publishes the external monitors, now and on every `Order::Read`.
///
/// `kept` has the last level of the monitors that did not confirm it.
pub fn run(orders: Receiver<Order>, mut kept: BTreeMap<String, u8>, publish: impl Fn(Vec<Screen>) -> bool) {
    let mut monitors: Vec<Monitor> = Vec::new();
    let mut read = true;
    // Levels to compare with what the monitors report once the slider rests.
    let mut sent: BTreeMap<String, u8> = BTreeMap::new();
    loop {
        if read {
            monitors = find();
            for m in &mut monitors {
                if let (Some(level), Some(_)) = (kept.get(&m.screen.id), m.screen.level) {
                    m.screen.level = Some(*level);
                    m.screen.unconfirmed = true;
                }
            }
            if !publish(monitors.iter().map(|m| m.screen.clone()).collect()) {
                return;
            }
        }
        let wait = if sent.is_empty() { Duration::MAX } else { SETTLE };
        let first = match orders.recv_timeout(wait) {
            Ok(order) => order,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                for (id, level) in std::mem::take(&mut sent) {
                    let Some(m) = monitors.iter().find(|m| m.screen.id == id) else { continue };
                    let Some((now, max)) = (0..ATTEMPTS).find_map(|_| brightness(m.handle)) else { continue };
                    if confirms(level, percent(now, max)) {
                        kept.remove(&id);
                    } else {
                        kept.insert(id, level);
                    }
                }
                // Shows the outcome.
                read = true;
                continue;
            }
        };
        // A dragged slider sends faster than a monitor listens; only the last value counts.
        let (again, levels) = latest(std::iter::once(first).chain(orders.try_iter()));
        for (id, level) in levels {
            if let Some(m) = monitors.iter().find(|m| m.screen.id == id && m.max > 0) {
                let value = (level as u32 * m.max + 50) / 100;
                _ = (0..ATTEMPTS).any(|_| unsafe { SetVCPFeature(m.handle, BRIGHTNESS, value) } != 0);
                sent.insert(id, level);
            }
        }
        read = again;
    }
}

fn latest(orders: impl Iterator<Item = Order>) -> (bool, BTreeMap<String, u8>) {
    let (mut read, mut levels) = (false, BTreeMap::new());
    for order in orders {
        match order {
            Order::Read => read = true,
            Order::Set(id, level) => _ = levels.insert(id, level),
        }
    }
    (read, levels)
}

fn find() -> Vec<Monitor> {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
        true.into()
    }
    let mut displays: Vec<HMONITOR> = Vec::new();
    unsafe { _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut displays as *mut _ as isize)) };
    let names = names();
    displays.into_iter().flat_map(|d| open(d, &names)).collect()
}

fn open(display: HMONITOR, names: &BTreeMap<String, String>) -> Vec<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut count = 0;
    let mut physical = Vec::new();
    unsafe {
        _ = GetMonitorInfoW(display, &mut info as *mut _ as _);
        if GetNumberOfPhysicalMonitorsFromHMONITOR(display, &mut count).is_ok() {
            physical.resize(count as usize, PHYSICAL_MONITOR::default());
            if GetPhysicalMonitorsFromHMONITOR(display, &mut physical).is_err() {
                return vec![];
            }
        }
    }
    let device = text(&info.szDevice);
    // The panel of a laptop has no such commands.
    let Some(name) = names.get(&device) else { return vec![] };
    let mut found = Vec::new();
    for (i, p) in physical.into_iter().enumerate() {
        let screen = Screen {
            id: format!("{device}:{i}"),
            name: name.clone(),
            level: None,
            unconfirmed: false,
        };
        // Owned from here on, so a monitor that does not answer is closed too.
        let mut monitor = Monitor { handle: p.hPhysicalMonitor, screen, max: 0 };
        if let Some((now, max)) = (0..ATTEMPTS).find_map(|_| brightness(monitor.handle)) {
            monitor.max = max;
            monitor.screen.level = Some(percent(now, max));
        }
        found.push(monitor);
    }
    found
}

fn brightness(monitor: HANDLE) -> Option<(u32, u32)> {
    let (mut now, mut max) = (0, 0);
    let ok = unsafe { GetVCPFeatureAndVCPFeatureReply(monitor, BRIGHTNESS, None, &mut now, Some(&mut max)) };
    (ok != 0 && max > 0).then_some((now, max))
}

/// Some monitors have fewer steps than 100.
fn confirms(sent: u8, reported: u8) -> bool {
    sent.abs_diff(reported) <= 5
}

fn percent(now: u32, max: u32) -> u8 {
    ((now.min(max) * 100 + max / 2) / max) as u8
}

/// Models of the external monitors by display device, such as `\\.\DISPLAY1`.
fn names() -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    unsafe {
        let (mut p, mut m) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut p, &mut m).is_err() {
            return names;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); p as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
        let read = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut p, paths.as_mut_ptr(), &mut m, modes.as_mut_ptr(), None);
        if read.is_err() {
            return names;
        }
        for path in &paths[..p as usize] {
            if built_in(path.targetInfo.outputTechnology) {
                continue;
            }
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of_val(&source) as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of_val(&target) as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) == 0 && DisplayConfigGetDeviceInfo(&mut target.header) == 0 {
                names.insert(text(&source.viewGdiDeviceName), text(&target.monitorFriendlyDeviceName));
            }
        }
    }
    names
}

fn built_in(output: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> bool {
    [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    ]
    .contains(&output)
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|u| *u == 0).next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_level_of_each_monitor_is_sent() {
        let set = |id: &str, level| Order::Set(id.into(), level);
        let (read, levels) = latest([set("a", 10), set("b", 5), set("a", 30), Order::Read].into_iter());
        assert!(read);
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), [("a".into(), 30), ("b".into(), 5)]);
    }

    #[test]
    fn percent_uses_the_range_of_the_monitor() {
        assert_eq!((percent(0, 100), percent(75, 100), percent(255, 255), percent(127, 255)), (0, 75, 100, 50));
        assert_eq!(percent(300, 100), 100);
        assert!(confirms(33, 30) && !confirms(10, 0));
    }
}
