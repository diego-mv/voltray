//! Logitech mice, keyboards and headsets through HID++ 2.0, over a receiver, cable or Bluetooth.

use crate::domain::{Kind, Link, Reading};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x046d;
/// Marks our requests so replies to Logitech G HUB are not mistaken for ours.
const SOFTWARE_ID: u8 = 0x0b;
const LONG: u8 = 0x11;
const DIRECT: u8 = 0xff;

const DEVICE_NAME: u16 = 0x0005;
const BATTERY_STATUS: u16 = 0x1000;
const BATTERY_VOLTAGE: u16 = 0x1001;
const UNIFIED_BATTERY: u16 = 0x1004;

pub fn poll(api: &HidApi) -> Vec<Reading> {
    let mut out = Vec::new();
    for info in api.device_list().filter(|d| is_long_channel(d)) {
        let Ok(long) = info.open_device(api) else { continue };
        // Windows splits short and long reports into separate collections. Receivers
        // answer "not connected" on the short one, which avoids waiting for a timeout.
        let short = api
            .device_list()
            .find(|d| {
                d.vendor_id() == VENDOR
                    && d.product_id() == info.product_id()
                    && d.interface_number() == info.interface_number()
                    && d.usage_page() == 0xff00
                    && d.usage() == 1
            })
            .and_then(|d| d.open_device(api).ok());
        let channel = Channel { long, short };
        let pid = info.product_id();
        let wired = if info.usage_page() == 0xff43 { Link::Bluetooth } else { Link::Cable };
        let direct = channel.device(DIRECT, pid, wired);
        if direct.is_some() {
            out.extend(direct);
        } else if info.usage_page() == 0xff00 {
            out.extend((1..=6).filter_map(|slot| channel.device(slot, pid, Link::Receiver)));
        }
    }
    out
}

fn is_long_channel(d: &DeviceInfo) -> bool {
    d.vendor_id() == VENDOR && matches!((d.usage_page(), d.usage()), (0xff00, 0x0002) | (0xff43, 0x0202))
}

struct Channel {
    long: HidDevice,
    short: Option<HidDevice>,
}

#[derive(Debug, PartialEq)]
enum Reply {
    Data([u8; 16]),
    Refused,
    Unrelated,
}

impl Channel {
    fn device(&self, slot: u8, pid: u16, link: Link) -> Option<Reading> {
        let (level, charging) = self.battery(slot)?;
        let (name, kind) = self.identity(slot).unwrap_or_else(|| ("Logitech device".into(), Kind::Other));
        Some(Reading { id: format!("logi:{pid:04x}:{slot}"), name, kind, level, charging, parts: vec![], link })
    }

    fn battery(&self, slot: u8) -> Option<(u8, bool)> {
        if let Some(f) = self.feature(slot, UNIFIED_BATTERY)? {
            return parse_unified(&self.call(slot, f, 1, [0; 3])?);
        }
        if let Some(f) = self.feature(slot, BATTERY_STATUS)? {
            return parse_status(&self.call(slot, f, 0, [0; 3])?);
        }
        if let Some(f) = self.feature(slot, BATTERY_VOLTAGE)? {
            return parse_voltage(&self.call(slot, f, 0, [0; 3])?);
        }
        None
    }

    fn identity(&self, slot: u8) -> Option<(String, Kind)> {
        let f = self.feature(slot, DEVICE_NAME)??;
        let len = self.call(slot, f, 0, [0; 3])?[0] as usize;
        let mut name = Vec::with_capacity(len);
        while name.len() < len {
            let chunk = self.call(slot, f, 1, [name.len() as u8, 0, 0])?;
            name.extend(chunk.iter().take(len - name.len()).take_while(|b| **b != 0));
            if chunk[0] == 0 {
                break;
            }
        }
        let kind = match self.call(slot, f, 2, [0; 3])?[0] {
            0 => Kind::Keyboard,
            3..=5 => Kind::Mouse,
            8 => Kind::Headphones,
            _ => Kind::Other,
        };
        Some((String::from_utf8_lossy(&name).trim().to_string(), kind))
    }

    /// Outer `None`: the device did not answer. Inner `None`: it lacks the feature.
    fn feature(&self, slot: u8, id: u16) -> Option<Option<u8>> {
        let [hi, lo] = id.to_be_bytes();
        let index = self.call(slot, 0, 0, [hi, lo, 0])?[0];
        Some((index != 0).then_some(index))
    }

    fn call(&self, slot: u8, feature: u8, function: u8, params: [u8; 3]) -> Option<[u8; 16]> {
        let mut request = [0u8; 20];
        request[..4].copy_from_slice(&[LONG, slot, feature, function << 4 | SOFTWARE_ID]);
        request[4..7].copy_from_slice(&params);
        self.long.write(&request).ok()?;

        let deadline = Instant::now() + Duration::from_millis(400);
        let mut buf = [0u8; 64];
        while Instant::now() < deadline {
            for dev in [Some(&self.long), self.short.as_ref()].into_iter().flatten() {
                let n = dev.read_timeout(&mut buf, 10).ok()?;
                match classify(&buf[..n], &request) {
                    Reply::Data(d) => return Some(d),
                    Reply::Refused => return None,
                    Reply::Unrelated => {}
                }
            }
        }
        None
    }
}

fn classify(packet: &[u8], request: &[u8; 20]) -> Reply {
    if packet.len() < 7 || packet[1] != request[1] {
        return Reply::Unrelated;
    }
    // 0x8f is a receiver (HID++ 1.0) error, 0xff a device (HID++ 2.0) error.
    if matches!(packet[2], 0x8f | 0xff) && packet[3..5] == request[2..4] {
        return Reply::Refused;
    }
    if packet[0] == LONG && packet.len() >= 20 && packet[2..4] == request[2..4] {
        let mut d = [0; 16];
        d.copy_from_slice(&packet[4..20]);
        return Reply::Data(d);
    }
    Reply::Unrelated
}

fn parse_unified(d: &[u8; 16]) -> Option<(u8, bool)> {
    let charging = matches!(d[2], 1..=3);
    // Percentage is optional; without it the device only reports a coarse level flag.
    let level = match (d[0], d[1]) {
        (1..=100, _) => d[0],
        (0, f) if f & 8 != 0 => 100,
        (0, f) if f & 4 != 0 => 55,
        (0, f) if f & 2 != 0 => 20,
        (0, f) if f & 1 != 0 => 5,
        _ => return None,
    };
    Some((level, charging))
}

fn parse_status(d: &[u8; 16]) -> Option<(u8, bool)> {
    let charging = matches!(d[2], 1..=4);
    // Devices report 0 while charging because the level is unknown.
    (1..=100).contains(&d[0]).then_some((d[0], charging))
}

fn parse_voltage(d: &[u8; 16]) -> Option<(u8, bool)> {
    let mv = u16::from_be_bytes([d[0], d[1]]);
    (3000..=4500).contains(&mv).then(|| (lipo_percent(mv), d[2] & 0x80 != 0))
}

/// Approximate discharge curve of a single lithium cell.
fn lipo_percent(mv: u16) -> u8 {
    const CURVE: [(u16, u8); 9] =
        [(3500, 0), (3610, 5), (3690, 10), (3740, 20), (3790, 40), (3870, 60), (3980, 80), (4080, 90), (4180, 100)];
    if mv <= CURVE[0].0 {
        return 0;
    }
    for w in CURVE.windows(2) {
        let ((v0, p0), (v1, p1)) = (w[0], w[1]);
        if mv <= v1 {
            return p0 + ((mv - v0) as u32 * (p1 - p0) as u32 / (v1 - v0) as u32) as u8;
        }
    }
    100
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(bytes: &[u8]) -> [u8; 16] {
        let mut d = [0; 16];
        d[..bytes.len()].copy_from_slice(bytes);
        d
    }

    #[test]
    fn unified_battery_uses_percentage_or_falls_back_to_flags() {
        assert_eq!(parse_unified(&data(&[73, 8, 0])), Some((73, false)));
        assert_eq!(parse_unified(&data(&[73, 8, 1])), Some((73, true)));
        assert_eq!(parse_unified(&data(&[0, 2, 0])), Some((20, false)));
        assert_eq!(parse_unified(&data(&[0, 0, 0])), None);
    }

    #[test]
    fn unknown_level_while_charging_is_not_reported_as_empty() {
        assert_eq!(parse_status(&data(&[0, 0, 1])), None);
        assert_eq!(parse_status(&data(&[50, 20, 0])), Some((50, false)));
    }

    #[test]
    fn voltage_maps_to_a_monotonic_percentage() {
        assert_eq!(lipo_percent(3400), 0);
        assert_eq!(lipo_percent(4200), 100);
        assert!((3400..4300).all(|v| lipo_percent(v) <= lipo_percent(v + 1)));
        assert_eq!(parse_voltage(&data(&[0x0f, 0x8c, 0x80])), Some((80, true)));
    }

    #[test]
    fn replies_are_matched_to_the_request() {
        let mut request = [0u8; 20];
        request[..4].copy_from_slice(&[LONG, 1, 6, 0x1b]);
        let mut ok = request;
        ok[4] = 42;
        assert_eq!(classify(&ok, &request), Reply::Data(data(&[42])));
        assert_eq!(classify(&[0x10, 1, 0x8f, 6, 0x1b, 9, 0], &request), Reply::Refused);
        let mut other_app = ok;
        other_app[3] = 0x11;
        assert_eq!(classify(&other_app, &request), Reply::Unrelated);
        assert_eq!(classify(&[], &request), Reply::Unrelated);
    }
}
