//! Throughput and latency of the connection that reaches the internet.

use super::Net;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::*;

/// Public resolver used to choose the active interface and measure latency.
const PROBE: u32 = u32::from_ne_bytes([1, 1, 1, 1]);
const PING_EVERY: Duration = Duration::from_secs(5);
const UNKNOWN: u32 = u32::MAX;
const WIFI: u32 = 71;

pub struct Meter {
    last: Option<(u32, u64, u64, Instant)>,
    ping: Arc<AtomicU32>,
    pinged: Option<Instant>,
    pub samples: u32,
}

impl Default for Meter {
    fn default() -> Self {
        Meter { last: None, ping: Arc::new(AtomicU32::new(UNKNOWN)), pinged: None, samples: 0 }
    }
}

impl Meter {
    /// `None` when there is no route to the internet.
    pub fn sample(&mut self) -> Option<Net> {
        self.samples = self.samples.saturating_add(1);
        let mut index = 0;
        let mut row = MIB_IF_ROW2::default();
        unsafe {
            if GetBestInterface(PROBE, &mut index) != 0 {
                return None;
            }
            row.InterfaceIndex = index;
            GetIfEntry2(&mut row).ok().ok()?;
        }
        if self.pinged.is_none_or(|t| t.elapsed() >= PING_EVERY) {
            self.pinged = Some(Instant::now());
            // Its own thread: an echo can block for a second and would stall volume changes.
            let slot = self.ping.clone();
            std::thread::spawn(move || slot.store(ping().unwrap_or(UNKNOWN), Ordering::Relaxed));
        }
        let now = Instant::now();
        let before = self.last.replace((index, row.InOctets, row.OutOctets, now));
        let (down, up) = match before {
            Some((i, rx, tx, at)) if i == index => {
                let seconds = now.duration_since(at).as_secs_f64().max(0.001);
                let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 * 8.0 / seconds;
                (rate(row.InOctets, rx), rate(row.OutOctets, tx))
            }
            _ => (0.0, 0.0),
        };
        let ping = self.ping.load(Ordering::Relaxed);
        Some(Net { wifi: row.Type == WIFI, down, up, ping_ms: (ping != UNKNOWN).then_some(ping) })
    }
}

fn ping() -> Option<u32> {
    let mut reply = [0u8; size_of::<ICMP_ECHO_REPLY>() + 64];
    unsafe {
        let handle = IcmpCreateFile().ok()?;
        let payload = [0u8; 8];
        let n = IcmpSendEcho(
            handle, PROBE, payload.as_ptr() as _, payload.len() as u16, None, reply.as_mut_ptr() as _, reply.len() as u32, 1000,
        );
        _ = IcmpCloseHandle(handle);
        if n == 0 {
            return None;
        }
        let reply = std::ptr::read_unaligned(reply.as_ptr() as *const ICMP_ECHO_REPLY);
        (reply.Status == 0).then_some(reply.RoundTripTime)
    }
}
