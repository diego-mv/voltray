//! Decides what the tray icon says. The most urgent fact wins.

use crate::domain::Device;
use std::collections::HashSet;

/// Seconds over the limit before a temperature is shown.
const HEAT_AFTER: u64 = 60;
/// Degrees below the limit and points over it that end each warning.
const COOLED: f32 = 5.0;
const RECOVERED: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Heat(u32),
    Low(u8),
    Level { level: u8, charging: bool },
    Empty,
}

/// Remembers active warnings, so a value around its limit does not make the icon flicker.
#[derive(Default)]
pub struct Watch {
    /// Processor and graphics.
    chips: [Chip; 2],
    low: HashSet<String>,
}

#[derive(Default)]
struct Chip {
    since: Option<u64>,
    shown: Option<f32>,
}

impl Watch {
    /// Takes new temperatures. A limit of 0 turns the warning off.
    pub fn observe(&mut self, temperatures: [Option<f32>; 2], limit: u8, now: u64) {
        let limit = limit as f32;
        for (chip, degrees) in self.chips.iter_mut().zip(temperatures) {
            let Some(degrees) = degrees.filter(|_| limit > 0.0) else {
                *chip = Chip::default();
                continue;
            };
            chip.since = (degrees >= limit).then(|| chip.since.unwrap_or(now));
            let long = chip.since.is_some_and(|since| now.saturating_sub(since) > HEAT_AFTER);
            let stays = chip.shown.is_some() && degrees > limit - COOLED;
            chip.shown = (long || stays).then_some(degrees);
        }
    }

    /// Highest temperature with an active warning.
    pub fn hot(&self) -> Option<u32> {
        self.chips.iter().filter_map(|c| c.shown).max_by(f32::total_cmp).map(|t| t.round() as u32)
    }

    /// `pinned` is the device the user chose for the icon; it takes the place of the lowest one.
    pub fn sign(&mut self, devices: &[Device], alert_at: u8, heat_at: u8, pinned: Option<&str>) -> Sign {
        let in_use = || devices.iter().filter(|d| d.online && !d.reading.charging);
        let before = std::mem::take(&mut self.low);
        let is_low = |d: &&Device| {
            let limit = if before.contains(&d.reading.id) { alert_at.saturating_add(RECOVERED - 1) } else { alert_at };
            alert_at > 0 && d.reading.level <= limit
        };
        self.low = in_use().filter(is_low).map(|d| d.reading.id.clone()).collect();

        if let Some(degrees) = self.hot().filter(|_| heat_at > 0) {
            return Sign::Heat(degrees);
        }
        let level = |d: &Device| d.reading.level;
        if let Some(level) = in_use().filter(|d| self.low.contains(&d.reading.id)).map(level).min() {
            return Sign::Low(level.max(1));
        }
        let chosen = in_use().find(|d| Some(d.reading.id.as_str()) == pinned).map(level);
        if let Some(level) = chosen.or_else(|| in_use().map(level).min()) {
            return Sign::Level { level, charging: false };
        }
        match devices.iter().filter(|d| d.online).map(level).min() {
            Some(level) => Sign::Level { level, charging: true },
            None => Sign::Empty,
        }
    }
}

/// One line per connected device, the lowest first. Whole lines, up to what Windows accepts.
pub fn tip(devices: &[Device]) -> String {
    const MAX: usize = 127;
    let mut online: Vec<&Device> = devices.iter().filter(|d| d.online).collect();
    online.sort_by_key(|d| d.reading.level);
    let mut tip = String::new();
    for d in online {
        let line = format!("{}{}: {}%", if tip.is_empty() { "" } else { "\n" }, d.reading.name, d.reading.level);
        if !tip.is_empty() && tip.encode_utf16().count() + line.encode_utf16().count() > MAX {
            break;
        }
        tip += &line;
    }
    if tip.is_empty() { "Voltray".into() } else { tip }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Kind, Link, Reading};
    use crate::estimate::Track;

    fn device(id: &str, level: u8, charging: bool) -> Device {
        let reading = Reading { id: id.into(), name: id.into(), kind: Kind::Other, level, charging, parts: vec![], link: Link::Cable };
        Device { reading, seen: 0, online: true, track: Track::default() }
    }

    fn sign(devices: &[Device]) -> Sign {
        Watch::default().sign(devices, 20, 85, None)
    }

    #[test]
    fn heat_needs_over_a_minute_and_ends_five_degrees_below() {
        let mut w = Watch::default();
        w.observe([Some(90.0), None], 85, 100);
        w.observe([Some(90.0), None], 85, 160);
        assert_eq!(w.hot(), None);
        w.observe([Some(90.0), Some(70.0)], 85, 161);
        assert_eq!(w.sign(&[device("a", 5, false)], 20, 85, None), Sign::Heat(90));
        w.observe([Some(80.6), None], 85, 170);
        assert_eq!(w.hot(), Some(81));
        w.observe([Some(80.0), None], 85, 180);
        assert_eq!(w.hot(), None);
        w.observe([Some(86.0), None], 85, 190);
        assert_eq!(w.hot(), None, "a new rise waits again");
    }

    #[test]
    fn a_short_dip_restarts_the_minute() {
        let mut w = Watch::default();
        w.observe([Some(90.0), None], 85, 0);
        w.observe([Some(84.0), None], 85, 50);
        w.observe([Some(90.0), None], 85, 70);
        assert_eq!(w.hot(), None);
    }

    #[test]
    fn low_battery_ends_three_points_over_the_limit_or_when_charging() {
        let mut w = Watch::default();
        let mut at = |level, charging| w.sign(&[device("a", level, charging)], 20, 85, None);
        assert_eq!(at(21, false), Sign::Level { level: 21, charging: false });
        assert_eq!(at(20, false), Sign::Low(20));
        assert_eq!(at(22, false), Sign::Low(22));
        assert_eq!(at(23, false), Sign::Level { level: 23, charging: false });
        assert_eq!(at(0, false), Sign::Low(1));
        assert_eq!(at(5, true), Sign::Level { level: 5, charging: true });
    }

    #[test]
    fn warnings_that_are_off_do_not_exist() {
        let mut w = Watch::default();
        w.observe([Some(99.0), None], 85, 0);
        w.observe([Some(99.0), None], 85, 100);
        assert_eq!(w.sign(&[device("a", 5, false)], 0, 0, None), Sign::Level { level: 5, charging: false });
        w.observe([Some(99.0), None], 0, 200);
        assert_eq!(w.hot(), None);
    }

    #[test]
    fn charging_shows_only_when_nothing_is_draining() {
        assert_eq!(sign(&[device("a", 30, true), device("b", 80, false)]), Sign::Level { level: 80, charging: false });
        assert_eq!(sign(&[device("a", 30, true), device("b", 80, true)]), Sign::Level { level: 30, charging: true });
    }

    #[test]
    fn disconnected_devices_do_not_count() {
        let gone = Device { online: false, ..device("a", 5, false) };
        assert_eq!(sign(&[]), Sign::Empty);
        assert_eq!(sign(std::slice::from_ref(&gone)), Sign::Empty);
        assert_eq!(sign(&[gone, device("b", 60, false)]), Sign::Level { level: 60, charging: false });
    }

    #[test]
    fn a_pinned_device_replaces_the_lowest_but_not_the_warnings() {
        let mut w = Watch::default();
        let mut with = |a| w.sign(&[device("a", a, false), device("b", 60, false)], 20, 85, Some("b"));
        assert_eq!(with(40), Sign::Level { level: 60, charging: false });
        assert_eq!(with(10), Sign::Low(10));
    }

    #[test]
    fn tip_lists_the_lowest_first_in_whole_lines() {
        assert_eq!(tip(&[device("a", 60, false), device("b", 20, true)]), "b: 20%\na: 60%");
        assert_eq!(tip(&[]), "Voltray");
        let many: Vec<_> = (0..9).map(|i| device(&format!("A long device name {i}"), 50 + i, false)).collect();
        let text = tip(&many);
        assert!(text.len() <= 127 && text.ends_with('%'), "{text}");
    }
}
