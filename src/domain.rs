//! Platform-independent model: readings, the device store and alert rules.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mouse,
    Keyboard,
    Headphones,
    Earbuds,
    Gamepad,
    Phone,
    Other,
}

/// Charge of one component of a device, such as the left earbud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub label: &'static str,
    pub level: u8,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Stable across restarts; per-device preferences are stored under it.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub level: u8,
    pub charging: bool,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub reading: Reading,
    pub seen: Instant,
    pub online: bool,
}

/// Wireless devices sleep and stop answering, so one missed poll is not a disconnection.
pub const OFFLINE_AFTER: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub struct Store {
    pub devices: Vec<Device>,
    alerted: HashSet<String>,
}

impl Store {
    /// Merges one poll into the store. Known devices keep their position.
    pub fn apply(&mut self, readings: Vec<Reading>, now: Instant) {
        for reading in dedupe(readings) {
            match self.devices.iter_mut().find(|d| d.reading.id == reading.id) {
                Some(d) => *d = Device { reading, seen: now, online: true },
                None => self.devices.push(Device { reading, seen: now, online: true }),
            }
        }
        for d in &mut self.devices {
            d.online = now.duration_since(d.seen) < OFFLINE_AFTER;
        }
    }

    /// Devices that just dropped to `threshold`. Each fires once until it charges or recovers.
    pub fn take_alerts(&mut self, threshold: u8) -> Vec<Reading> {
        let mut out = Vec::new();
        for d in self.devices.iter().filter(|d| d.online) {
            let r = &d.reading;
            if r.charging || r.level > threshold.saturating_add(5) {
                self.alerted.remove(&r.id);
            } else if r.level <= threshold && self.alerted.insert(r.id.clone()) {
                out.push(r.clone());
            }
        }
        out
    }
}

/// Windows can expose one device over both classic and low-energy Bluetooth, and a
/// vendor source can report it again. The first reading for a name wins, so sources
/// must be ordered from most to least precise.
fn dedupe(readings: Vec<Reading>) -> Vec<Reading> {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    readings
        .into_iter()
        .filter(|r| {
            // Bluetooth is the only transport that duplicates; two identical USB
            // devices share a name but are genuinely different.
            let fresh_name = !r.id.starts_with("bt:") || !names.contains(&r.name.to_lowercase());
            names.insert(r.name.to_lowercase());
            fresh_name && ids.insert(r.id.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(id: &str, name: &str, level: u8, charging: bool) -> Reading {
        Reading { id: id.into(), name: name.into(), kind: Kind::Other, level, charging, parts: vec![] }
    }

    #[test]
    fn bluetooth_duplicates_collapse_to_the_first_reading() {
        let mut s = Store::default();
        s.apply(vec![reading("bt:1", "Phone", 91, false), reading("bt:2", "phone", 60, false)], Instant::now());
        assert_eq!(s.devices.len(), 1);
        assert_eq!(s.devices[0].reading.level, 91);
    }

    #[test]
    fn identical_usb_devices_stay_separate() {
        let mut s = Store::default();
        s.apply(vec![reading("logi:1", "G305", 50, false), reading("logi:2", "G305", 70, false)], Instant::now());
        assert_eq!(s.devices.len(), 2);
    }

    #[test]
    fn silent_device_keeps_its_level_then_goes_offline() {
        let mut s = Store::default();
        let t = Instant::now();
        s.apply(vec![reading("a", "A", 50, false)], t);
        s.apply(vec![], t + Duration::from_secs(60));
        assert!(s.devices[0].online);
        s.apply(vec![], t + OFFLINE_AFTER);
        assert!(!s.devices[0].online);
        assert_eq!(s.devices[0].reading.level, 50);
    }

    #[test]
    fn low_battery_alerts_once_until_recovery() {
        let mut s = Store::default();
        let t = Instant::now();
        s.apply(vec![reading("a", "A", 20, false)], t);
        assert_eq!(s.take_alerts(20).len(), 1);
        assert!(s.take_alerts(20).is_empty());
        s.apply(vec![reading("a", "A", 22, false)], t);
        assert!(s.take_alerts(20).is_empty());
        s.apply(vec![reading("a", "A", 19, false)], t);
        assert!(s.take_alerts(20).is_empty(), "small rebound must not re-arm the alert");
        s.apply(vec![reading("a", "A", 80, false)], t);
        s.take_alerts(20);
        s.apply(vec![reading("a", "A", 15, false)], t);
        assert_eq!(s.take_alerts(20).len(), 1);
    }

    #[test]
    fn charging_devices_do_not_alert() {
        let mut s = Store::default();
        s.apply(vec![reading("a", "A", 5, true)], Instant::now());
        assert!(s.take_alerts(20).is_empty());
    }
}
