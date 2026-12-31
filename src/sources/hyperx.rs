//! HyperX Cloud Flight S dongle. Values verified against real hardware.

use crate::domain::{Kind, Link, Reading};
use hidapi::{HidApi, HidDevice};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x0951;
const PRODUCT: u16 = 0x16ea;
const USAGE_PAGE: u16 = 0xff13;

const POWER: u8 = 0x01;
const BATTERY: u8 = 0x02;
const CHARGING: u8 = 0x03;

pub fn poll(api: &HidApi) -> Vec<Reading> {
    api.device_list()
        .filter(|d| d.vendor_id() == VENDOR && d.product_id() == PRODUCT && d.usage_page() == USAGE_PAGE)
        .filter_map(|d| read(&d.open_device(api).ok()?))
        .collect()
}

fn read(dev: &HidDevice) -> Option<Reading> {
    if query(dev, POWER)?[4] == 0 {
        return None; // The dongle is plugged in but the headset is off.
    }
    let level = query(dev, BATTERY)?[7];
    let charging = query(dev, CHARGING)?[4] == 1;
    (level <= 100).then(|| Reading {
        id: "hyperx:16ea".into(),
        name: "HyperX Cloud Flight S".into(),
        kind: Kind::Headphones,
        level,
        charging,
        link: Link::Receiver,
        parts: vec![],
    })
}

fn request(command: u8) -> [u8; 62] {
    let mut r = [0u8; 62];
    r[..16].copy_from_slice(&[6, 0, 2, 0, 0x9a, 0, 0, 0x68, 0x4a, 0x8e, 0x0a, 0, 0, 0, 0xbb, command]);
    r
}

fn is_reply(packet: &[u8], command: u8) -> bool {
    packet.len() >= 8 && packet[0] == 0x0b && packet[2] == 0xbb && packet[3] == command
}

fn query(dev: &HidDevice, command: u8) -> Option<[u8; 64]> {
    let mut buf = [0u8; 64];
    for _ in 0..5 {
        dev.write(&request(command)).ok()?;
        let deadline = Instant::now() + Duration::from_millis(200);
        while Instant::now() < deadline {
            let n = dev.read_timeout(&mut buf, 50).ok()?;
            if is_reply(&buf[..n], command) {
                return Some(buf);
            }
        }
        // Asked too soon after another command, the dongle repeats its previous
        // reply and never sends the right one, so the request has to be repeated.
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_the_reply_to_its_own_command() {
        let captured = [0x0b, 0, 0xbb, 2, 0, 0x0f, 0xc4, 8, 0, 0, 0, 0];
        assert!(is_reply(&captured, BATTERY));
        assert!(!is_reply(&captured, CHARGING));
        assert!(!is_reply(&[], BATTERY));
    }
}
