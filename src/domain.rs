//! Platform-independent model: readings, the device store and alert rules.
//! Times are unix seconds, so they survive restarts.

use crate::estimate::Track;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    Receiver,
    Cable,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Left,
    Right,
    Case,
}

/// Charge of one component of a device, such as the left earbud.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub slot: Slot,
    pub level: u8,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    /// Stable across restarts; per-device preferences are stored under it.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub link: Link,
    pub level: u8,
    pub charging: bool,
    #[serde(default)]
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub reading: Reading,
    pub seen: u64,
    #[serde(skip)]
    pub online: bool,
    #[serde(default)]
    pub track: Track,
}

impl Device {
    pub fn minutes_left(&self) -> Option<u32> {
        self.track.minutes_left(self.reading.level, self.reading.charging)
    }
}

/// Wireless devices sleep and stop answering, so one missed poll is not a disconnection.
pub const OFFLINE_AFTER: u64 = 15 * 60;
const FORGET_AFTER: u64 = 60 * 24 * 3600;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub devices: Vec<Device>,
    #[serde(skip)]
    alerted: HashSet<String>,
    #[serde(default)]
    muted: HashMap<String, u64>,
}

impl Store {
    /// Merges one poll into the store. Known devices keep their position.
    pub fn apply(&mut self, readings: Vec<Reading>, now: u64) {
        for reading in dedupe(readings) {
            let at = self.devices.iter().position(|d| d.reading.id == reading.id).unwrap_or_else(|| {
                self.devices.push(Device { reading: reading.clone(), seen: now, online: true, track: Track::default() });
                self.devices.len() - 1
            });
            let d = &mut self.devices[at];
            d.track.observe(reading.level, reading.charging, now);
            d.reading = reading;
            d.seen = now;
        }
        for d in &mut self.devices {
            d.online = now.saturating_sub(d.seen) < OFFLINE_AFTER;
        }
        self.devices.retain(|d| now.saturating_sub(d.seen) < FORGET_AFTER);
    }

    /// Devices that just dropped to `threshold`. Each fires once until it charges,
    /// recovers or its reminder is due.
    pub fn take_alerts(&mut self, threshold: u8, now: u64) -> Vec<Device> {
        self.muted.retain(|_, until| *until > now);
        let mut out = Vec::new();
        for d in self.devices.iter().filter(|d| d.online) {
            let r = &d.reading;
            if r.charging || r.level > threshold.saturating_add(5) {
                self.alerted.remove(&r.id);
            } else if r.level <= threshold && !self.muted.contains_key(&r.id) && self.alerted.insert(r.id.clone()) {
                out.push(d.clone());
            }
        }
        out
    }

    /// Silences a device and lets it alert again after `until`.
    pub fn snooze(&mut self, id: &str, until: u64) {
        self.alerted.remove(id);
        self.muted.insert(id.to_string(), until);
    }
}

/// Raises one alert when the graphics card stays hot.
#[derive(Default)]
pub struct Heat {
    since: Option<u64>,
    alerted: bool,
    pub muted_until: u64,
}

pub const HEAT_MINUTES: u64 = 5;

impl Heat {
    pub fn observe(&mut self, temperature: f32, limit: u8, now: u64) -> bool {
        if temperature < limit as f32 {
            self.since = None;
            // Re-arm only after cooling down, not on every dip around the limit.
            self.alerted &= temperature > limit as f32 - 5.0;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if self.alerted || now < self.muted_until || now - since < HEAT_MINUTES * 60 {
            return false;
        }
        self.alerted = true;
        true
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

    const T: u64 = 1_000_000;

    fn reading(id: &str, name: &str, level: u8, charging: bool) -> Reading {
        let (kind, link) = (Kind::Other, Link::Receiver);
        Reading { id: id.into(), name: name.into(), kind, link, level, charging, parts: vec![] }
    }

    #[test]
    fn bluetooth_duplicates_collapse_to_the_first_reading() {
        let mut s = Store::default();
        s.apply(vec![reading("bt:1", "Phone", 91, false), reading("bt:2", "phone", 60, false)], T);
        assert_eq!(s.devices.len(), 1);
        assert_eq!(s.devices[0].reading.level, 91);
    }

    #[test]
    fn identical_usb_devices_stay_separate() {
        let mut s = Store::default();
        s.apply(vec![reading("logi:1", "G305", 50, false), reading("logi:2", "G305", 70, false)], T);
        assert_eq!(s.devices.len(), 2);
    }

    #[test]
    fn silent_device_keeps_its_level_then_goes_offline_then_is_forgotten() {
        let mut s = Store::default();
        s.apply(vec![reading("a", "A", 50, false)], T);
        s.apply(vec![], T + 60);
        assert!(s.devices[0].online);
        s.apply(vec![], T + OFFLINE_AFTER);
        assert!(!s.devices[0].online);
        assert_eq!(s.devices[0].reading.level, 50);
        s.apply(vec![], T + FORGET_AFTER);
        assert!(s.devices.is_empty());
    }

    #[test]
    fn low_battery_alerts_once_until_recovery() {
        let mut s = Store::default();
        s.apply(vec![reading("a", "A", 20, false)], T);
        assert_eq!(s.take_alerts(20, T).len(), 1);
        assert!(s.take_alerts(20, T).is_empty());
        s.apply(vec![reading("a", "A", 22, false)], T);
        assert!(s.take_alerts(20, T).is_empty());
        s.apply(vec![reading("a", "A", 19, false)], T);
        assert!(s.take_alerts(20, T).is_empty(), "small rebound must not re-arm the alert");
        s.apply(vec![reading("a", "A", 80, false)], T);
        s.take_alerts(20, T);
        s.apply(vec![reading("a", "A", 15, false)], T);
        assert_eq!(s.take_alerts(20, T).len(), 1);
    }

    #[test]
    fn snoozed_alert_returns_when_due() {
        let mut s = Store::default();
        s.apply(vec![reading("a", "A", 10, false)], T);
        assert_eq!(s.take_alerts(20, T).len(), 1);
        s.snooze("a", T + 600);
        assert!(s.take_alerts(20, T + 599).is_empty());
        assert_eq!(s.take_alerts(20, T + 600).len(), 1);
    }

    #[test]
    fn charging_devices_do_not_alert() {
        let mut s = Store::default();
        s.apply(vec![reading("a", "A", 5, true)], T);
        assert!(s.take_alerts(20, T).is_empty());
    }

    #[test]
    fn heat_alerts_once_after_five_minutes() {
        let mut h = Heat::default();
        assert!(!h.observe(87.0, 85, T));
        assert!(!h.observe(87.0, 85, T + 299));
        assert!(h.observe(87.0, 85, T + 300));
        assert!(!h.observe(87.0, 85, T + 900));
        h.observe(83.0, 85, T + 910);
        assert!(!h.observe(86.0, 85, T + 920) && !h.observe(86.0, 85, T + 1300), "a brief dip is the same episode");
        h.observe(60.0, 85, T + 1400);
        h.observe(86.0, 85, T + 1500);
        assert!(h.observe(86.0, 85, T + 1800));
    }

    #[test]
    fn store_round_trips_through_toml() {
        let mut s = Store::default();
        let mut r = reading("a", "A", 50, true);
        r.parts = vec![Part { slot: Slot::Case, level: 40, charging: false }];
        s.apply(vec![r], T);
        s.snooze("a", T + 600);
        let back: Store = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.devices[0].reading, s.devices[0].reading);
        assert_eq!(back.devices[0].track, s.devices[0].track);
        assert!(!back.devices[0].online);
        assert_eq!(back.muted, s.muted);
    }
}
