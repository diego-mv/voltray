//! Learns how fast each battery drains and charges, to estimate the time left.

use serde::{Deserialize, Serialize};

/// Longer silences are the device or the PC being off, not use. Must exceed the
/// slowest polling interval.
const MAX_GAP: u64 = 20 * 60;
const MIN_SPAN: u64 = 10 * 60;
const WINDOW: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    /// Seconds of observed use.
    active: u64,
    last: u64,
    charging: bool,
    /// (active seconds, level) at each level change since charging started or stopped.
    changes: Vec<(u64, u8)>,
    /// Percent per hour.
    #[serde(skip_serializing_if = "Option::is_none")]
    drain: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<f32>,
}

impl Track {
    /// `now` is in unix seconds.
    pub fn observe(&mut self, level: u8, charging: bool, now: u64) {
        let gap = now.saturating_sub(self.last);
        if self.last != 0 && gap <= MAX_GAP {
            self.active += gap;
        }
        self.last = now;

        let Some(&(_, previous)) = self.changes.last().filter(|_| self.charging == charging) else {
            return self.restart(level, charging);
        };
        let step = if charging { level as i32 - previous as i32 } else { previous as i32 - level as i32 };
        match step {
            0 => return,
            // Levels wobble by a point or two; a bigger jump back means a charge we did not see.
            -2..0 => return,
            i32::MIN..-2 => return self.restart(level, charging),
            _ => self.changes.push((self.active, level)),
        }
        if self.changes.len() > WINDOW {
            self.changes.remove(0);
        }
        // The first entry was caught partway through its level, so it is not a change.
        if let [_, (t0, l0), .., (t1, l1)] = self.changes[..]
            && t1 - t0 >= MIN_SPAN
        {
            let rate = l0.abs_diff(l1) as f32 * 3600.0 / (t1 - t0) as f32;
            *(if charging { &mut self.fill } else { &mut self.drain }) = Some(rate);
        }
    }

    fn restart(&mut self, level: u8, charging: bool) {
        self.charging = charging;
        self.changes = vec![(self.active, level)];
    }

    /// Minutes until empty, or until full while charging. `None` until learned.
    pub fn minutes_left(&self, level: u8, charging: bool) -> Option<u32> {
        let (rate, amount) = if charging { (self.fill?, 100 - level.min(100)) } else { (self.drain?, level) };
        (rate > 0.0).then(|| (amount as f32 * 60.0 / rate).round() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;

    fn run(track: &mut Track, start: u64, every: u64, levels: impl IntoIterator<Item = u8>, charging: bool) -> u64 {
        let mut now = start;
        for level in levels {
            track.observe(level, charging, now);
            now += every;
        }
        now
    }

    #[test]
    fn learns_drain_and_charge_separately() {
        let mut t = Track::default();
        // 1% every 6 minutes is 10% per hour.
        let now = run(&mut t, 1000, 6 * MIN, (40..=50).rev(), false);
        assert_eq!(t.minutes_left(40, false), Some(240));
        assert_eq!(t.minutes_left(40, true), None);
        run(&mut t, now, 3 * MIN, 40..=50, true);
        assert_eq!(t.minutes_left(50, true), Some(150));
        assert_eq!(t.minutes_left(50, false), Some(300), "charging keeps the learned drain");
    }

    #[test]
    fn needs_two_full_steps() {
        let mut t = Track::default();
        run(&mut t, 1000, 10 * MIN, [50, 49], false);
        assert_eq!(t.minutes_left(49, false), None);
    }

    #[test]
    fn time_switched_off_does_not_count_as_use() {
        let mut t = Track::default();
        let now = run(&mut t, 1000, 6 * MIN, (45..=50).rev(), false);
        run(&mut t, now + 12 * 3600, 6 * MIN, (40..=44).rev(), false);
        let left = t.minutes_left(40, false).unwrap();
        assert!((200..=250).contains(&left), "{left}");
    }

    #[test]
    fn small_rebounds_are_noise_and_big_ones_restart() {
        let mut t = Track::default();
        run(&mut t, 1000, 6 * MIN, [50, 49, 48, 49, 48, 47], false);
        assert!(t.minutes_left(47, false).is_some());
        let learned = t.drain;
        t.observe(90, false, 1000 + 60 * MIN);
        assert_eq!((t.changes.len(), t.drain), (1, learned));
    }
}
