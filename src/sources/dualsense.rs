//! Sony DualSense over USB or Bluetooth. Layout from Sony's Linux driver (hid-playstation).

use crate::domain::{Kind, Link, Reading};
use hidapi::HidApi;
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x054c;
const DUALSENSE: u16 = 0x0ce6;
const DUALSENSE_EDGE: u16 = 0x0df2;

pub fn poll(api: &HidApi) -> Vec<Reading> {
    api.device_list()
        .filter(|d| d.vendor_id() == VENDOR && matches!(d.product_id(), DUALSENSE | DUALSENSE_EDGE))
        .filter(|d| d.usage_page() == 1 && d.usage() == 5)
        .filter_map(|d| {
            let dev = d.open_device(api).ok()?;
            // Over Bluetooth the controller sends a short report without battery data
            // until the calibration report is read.
            let mut calibration = [0u8; 64];
            calibration[0] = 0x05;
            let _ = dev.get_feature_report(&mut calibration);

            let deadline = Instant::now() + Duration::from_millis(500);
            let mut buf = [0u8; 128];
            while Instant::now() < deadline {
                let n = dev.read_timeout(&mut buf, 100).ok()?;
                if let Some((level, charging)) = parse(&buf[..n]) {
                    let edge = d.product_id() == DUALSENSE_EDGE;
                    let serial = d.serial_number().filter(|s| !s.is_empty()).unwrap_or("usb");
                    return Some(Reading {
                        id: format!("dualsense:{serial}"),
                        name: if edge { "DualSense Edge" } else { "DualSense" }.into(),
                        kind: Kind::Gamepad,
                        level,
                        charging,
                        link: if buf[0] == 0x31 { Link::Bluetooth } else { Link::Cable },
                        parts: vec![],
                    });
                }
            }
            None
        })
        .collect()
}

fn parse(report: &[u8]) -> Option<(u8, bool)> {
    let status = match (report.first()?, report.len()) {
        (0x01, 64..) => report[53],
        (0x31, 78..) => report[54],
        _ => return None,
    };
    // Each unit is a 10% band; report its midpoint like the reference driver.
    let level = ((status & 0x0f) * 10 + 5).min(100);
    match status >> 4 {
        0 => Some((level, false)),
        1 => Some((level, true)),
        2 => Some((100, true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: u8, len: usize, offset: usize, status: u8) -> Vec<u8> {
        let mut r = vec![0; len];
        r[0] = id;
        r[offset] = status;
        r
    }

    #[test]
    fn parses_usb_and_bluetooth_reports() {
        assert_eq!(parse(&report(0x01, 64, 53, 0x07)), Some((75, false)));
        assert_eq!(parse(&report(0x31, 78, 54, 0x13)), Some((35, true)));
        assert_eq!(parse(&report(0x01, 64, 53, 0x2a)), Some((100, true)));
        assert_eq!(parse(&report(0x01, 64, 53, 0x0a)), Some((100, false)));
    }

    #[test]
    fn ignores_short_bluetooth_reports_and_charge_errors() {
        assert_eq!(parse(&[0x01; 10]), None);
        assert_eq!(parse(&report(0x01, 64, 53, 0xf5)), None);
        assert_eq!(parse(&[]), None);
    }
}
