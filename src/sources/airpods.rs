//! AirPods and Beats, from the status they broadcast over Bluetooth Low Energy.

use crate::domain::{Kind, Link, Part, Reading, Slot};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Devices::Bluetooth::Advertisement::*;
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::DataReader;

const APPLE: u16 = 0x004c;
/// Broadcasts are anonymous, so distance is the only way to skip a neighbour's AirPods.
const MIN_RSSI: i16 = -65;

type Seen = Arc<Mutex<HashMap<u16, (i16, Reading)>>>;

pub struct Scan {
    watcher: BluetoothLEAdvertisementWatcher,
    seen: Seen,
    started: Instant,
}

impl Scan {
    /// `None` when Bluetooth is off or missing.
    pub fn start() -> Option<Scan> {
        let seen: Seen = Arc::default();
        let watcher = BluetoothLEAdvertisementWatcher::new().ok()?;
        let sink = seen.clone();
        let handler = TypedEventHandler::new(
            move |_, args: windows::core::Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
                if let Some(args) = args.as_ref() {
                    let rssi = args.RawSignalStrengthInDBm()?;
                    for section in args.Advertisement()?.GetManufacturerDataByCompanyId(APPLE)? {
                        let reader = DataReader::FromBuffer(&section.Data()?)?;
                        let mut data = vec![0u8; reader.UnconsumedBufferLength()? as usize];
                        reader.ReadBytes(&mut data)?;
                        if let Some((model, reading)) = parse(&data).filter(|_| rssi >= MIN_RSSI) {
                            let mut seen = sink.lock().unwrap();
                            if seen.get(&model).is_none_or(|(best, _)| rssi >= *best) {
                                seen.insert(model, (rssi, reading));
                            }
                        }
                    }
                }
                Ok(())
            },
        );
        watcher.Received(&handler).ok()?;
        watcher.Start().ok()?;
        Some(Scan { watcher, seen, started: Instant::now() })
    }

    pub fn finish(self, window: Duration) -> Vec<Reading> {
        std::thread::sleep(window.saturating_sub(self.started.elapsed()));
        let _ = self.watcher.Stop();
        self.seen.lock().unwrap().drain().map(|(_, (_, r))| r).collect()
    }
}

fn parse(d: &[u8]) -> Option<(u16, Reading)> {
    // Type 7, 25 bytes, status message. Other prefixes are pairing broadcasts.
    if d.len() < 27 || d[..3] != [0x07, 0x19, 0x01] {
        return None;
    }
    let model = u16::from_be_bytes([d[3], d[4]]);
    let (name, over_ear) = describe(model);
    // The nibbles follow the primary bud, which this bit says is the left or right one.
    let left_primary = d[5] & 0x20 != 0;
    let (hi, lo) = (d[6] >> 4, d[6] & 0x0f);
    let (left, right) = if left_primary { (lo, hi) } else { (hi, lo) };
    let flags = d[7] >> 4;
    let (left_charging, right_charging) =
        if left_primary { (flags & 1 != 0, flags & 2 != 0) } else { (flags & 2 != 0, flags & 1 != 0) };

    let part = |slot, nibble: u8, charging| {
        // 15 means the component is not connected.
        (nibble <= 10).then_some(Part { slot, level: nibble * 10, charging })
    };
    let buds: Vec<Part> =
        [part(Slot::Left, left, left_charging), part(Slot::Right, right, right_charging)].into_iter().flatten().collect();
    let case = part(Slot::Case, d[7] & 0x0f, flags & 4 != 0);
    let weakest = buds.iter().min_by_key(|p| p.level).or(case.as_ref())?;
    let (level, charging) = (weakest.level, weakest.charging);
    let parts = if over_ear { vec![] } else { buds.into_iter().chain(case).collect() };
    let kind = if over_ear { Kind::Headphones } else { Kind::Earbuds };
    Some((model, Reading { id: format!("apple:{model:04x}"), name: name.into(), kind, level, charging, parts, link: Link::Bluetooth }))
}

fn describe(model: u16) -> (&'static str, bool) {
    match model {
        0x0220 => ("AirPods", false),
        0x0f20 => ("AirPods 2", false),
        0x1320 => ("AirPods 3", false),
        0x1920 | 0x1b20 => ("AirPods 4", false),
        0x0e20 => ("AirPods Pro", false),
        0x1420 | 0x2420 => ("AirPods Pro 2", false),
        0x0a20 | 0x1f20 => ("AirPods Max", true),
        _ => ("Apple earbuds", false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(status: u8, pods: u8, case: u8) -> Vec<u8> {
        let mut d = vec![0x07, 0x19, 0x01, 0x0e, 0x20, status, pods, case];
        d.resize(27, 0);
        d
    }

    fn levels(r: &Reading) -> Vec<(Slot, u8, bool)> {
        r.parts.iter().map(|p| (p.slot, p.level, p.charging)).collect()
    }

    #[test]
    fn swaps_sides_with_the_primary_bud() {
        let (_, r) = parse(&packet(0x20, 0x95, 0x17)).unwrap();
        assert_eq!(levels(&r), [(Slot::Left, 50, true), (Slot::Right, 90, false), (Slot::Case, 70, false)]);
        assert_eq!((r.level, r.charging), (50, true));
        let (_, r) = parse(&packet(0x00, 0x95, 0x17)).unwrap();
        assert_eq!(levels(&r), [(Slot::Left, 90, false), (Slot::Right, 50, true), (Slot::Case, 70, false)]);
    }

    #[test]
    fn disconnected_components_are_omitted() {
        let (_, r) = parse(&packet(0x20, 0xf8, 0x0f)).unwrap();
        assert_eq!(levels(&r), [(Slot::Left, 80, false)]);
        assert!(parse(&packet(0x20, 0xff, 0x0f)).is_none());
    }

    #[test]
    fn rejects_other_apple_broadcasts() {
        assert!(parse(&[0x10, 0x05, 0x01]).is_none());
        assert!(parse(&[]).is_none());
    }
}
