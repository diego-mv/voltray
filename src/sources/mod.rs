//! Battery sources. Each one turns a transport or vendor protocol into `Reading`s.

mod airpods;
mod dualsense;
mod hyperx;
mod logitech;
mod windows_bt;

use crate::domain::Reading;
use hidapi::HidApi;
use std::time::Duration;

/// Polls every source. Vendor protocols come first because they are more precise
/// than the 10% steps most Bluetooth headsets report to Windows.
pub fn poll() -> Vec<Reading> {
    // The radio scan is a fixed wait, so it overlaps the HID queries.
    let scan = airpods::Scan::start();
    let mut out = Vec::new();
    if let Ok(api) = HidApi::new() {
        out.extend(logitech::poll(&api));
        out.extend(hyperx::poll(&api));
        out.extend(dualsense::poll(&api));
    }
    if let Some(scan) = scan {
        out.extend(scan.finish(Duration::from_millis(3000)));
    }
    out.extend(windows_bt::poll());
    out
}
