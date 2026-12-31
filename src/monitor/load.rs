//! Processor, memory and graphics load.

use super::{Gpu, Load};
use std::time::Instant;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{FILETIME, LUID};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Default)]
pub struct Loads {
    /// (idle, total) in 100 ns units.
    cpu: Option<(u64, u64)>,
    gpu: Option<Adapter>,
    searched: bool,
}

pub fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

impl Loads {
    pub fn sample(&mut self) -> Load {
        let (mut idle, mut kernel, mut user) = Default::default();
        unsafe { _ = GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
        // Kernel time includes idle time.
        let now = (ticks(idle), ticks(kernel) + ticks(user));
        let cpu = self.cpu.replace(now).map_or(0.0, |before| busy(before, now));

        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { _ = GlobalMemoryStatusEx(&mut memory) };

        if !self.searched {
            self.searched = true;
            self.gpu = Adapter::largest();
        }
        Load {
            cpu,
            cpu_temperature: crate::sensor::temperature(),
            ram_used: memory.ullTotalPhys - memory.ullAvailPhys,
            ram_total: memory.ullTotalPhys,
            gpu: self.gpu.as_mut().map(Adapter::sample),
        }
    }
}

fn busy(before: (u64, u64), now: (u64, u64)) -> f32 {
    let total = now.1.saturating_sub(before.1);
    let idle = now.0.saturating_sub(before.0).min(total);
    if total == 0 { 0.0 } else { (total - idle) as f32 * 100.0 / total as f32 }
}

/// Reads the counters behind Task Manager, which work for any graphics vendor
/// and need no vendor library in the process.
struct Adapter {
    handle: u32,
    luid: LUID,
    nodes: u32,
    segments: Vec<u32>,
    running: Vec<i64>,
    at: Instant,
}

impl Adapter {
    /// The adapter with the most dedicated memory, which skips integrated graphics
    /// and the software renderer when there is a real card.
    fn largest() -> Option<Adapter> {
        let mut list = [D3DKMT_ADAPTERINFO::default(); 16];
        let mut request = D3DKMT_ENUMADAPTERS2 { NumAdapters: list.len() as u32, pAdapters: list.as_mut_ptr() };
        unsafe { D3DKMTEnumAdapters2(&mut request) }.ok().ok()?;
        list[..(request.NumAdapters as usize).min(16)]
            .iter()
            .filter_map(|a| {
                let info = query(a.AdapterLuid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0)?;
                let info = unsafe { info.AdapterInformation };
                let mut dedicated = 0;
                let segments = (0..info.NbSegments)
                    .filter(|s| {
                        let Some(r) = query(a.AdapterLuid, D3DKMT_QUERYSTATISTICS_SEGMENT, *s) else { return false };
                        let segment = unsafe { r.SegmentInformation };
                        let local = segment.Aperture == 0;
                        dedicated += if local { segment.CommitLimit } else { 0 };
                        local
                    })
                    .collect();
                let adapter = Adapter {
                    handle: a.hAdapter,
                    luid: a.AdapterLuid,
                    nodes: info.NodeCount,
                    segments,
                    running: vec![],
                    at: Instant::now(),
                };
                (dedicated > 0).then_some((dedicated, adapter))
            })
            .max_by_key(|(dedicated, _)| *dedicated)
            .map(|(_, adapter)| adapter)
    }

    fn sample(&mut self) -> Gpu {
        let running: Vec<i64> = (0..self.nodes)
            .map(|n| {
                query(self.luid, D3DKMT_QUERYSTATISTICS_NODE, n)
                    .map_or(0, |r| unsafe { r.NodeInformation.GlobalInformation.RunningTime })
            })
            .collect();
        let elapsed = self.at.elapsed().as_secs_f64() * 1e7;
        // Engines run in parallel; like Task Manager, report the busiest one.
        let load = running.iter().zip(&self.running).map(|(now, before)| (now - before) as f64 * 100.0 / elapsed);
        let load = load.fold(0.0, f64::max).clamp(0.0, 100.0) as f32;
        self.running = running;
        self.at = Instant::now();
        let memory_used = self
            .segments
            .iter()
            .filter_map(|s| query(self.luid, D3DKMT_QUERYSTATISTICS_SEGMENT, *s))
            .map(|r| unsafe { r.SegmentInformation.BytesResident })
            .sum();
        Gpu { load, temperature: self.temperature(), memory_used }
    }

    fn temperature(&self) -> Option<f32> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut request = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.handle,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: &mut data as *mut _ as _,
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        unsafe { D3DKMTQueryAdapterInfo(&mut request) }.ok().ok()?;
        // Tenths of a degree; 0 means unsupported.
        (data.Temperature > 0).then_some(data.Temperature as f32 / 10.0)
    }
}

fn query(luid: LUID, kind: D3DKMT_QUERYSTATISTICS_TYPE, index: u32) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut q = D3DKMT_QUERYSTATISTICS { Type: kind, AdapterLuid: luid, ..Default::default() };
    if kind == D3DKMT_QUERYSTATISTICS_NODE {
        q.Anonymous.QueryNode = D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: index };
    } else if kind == D3DKMT_QUERYSTATISTICS_SEGMENT {
        q.Anonymous.QuerySegment = D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT { SegmentId: index };
    }
    // The call writes its result into the request despite the const signature.
    unsafe { D3DKMTQueryStatistics(&raw mut q) }.ok().ok()?;
    Some(q.QueryResult)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_time_excludes_idle_and_survives_odd_counters() {
        assert_eq!(busy((0, 0), (75, 100)), 25.0);
        assert_eq!(busy((5, 5), (5, 5)), 0.0);
        assert_eq!(busy((0, 0), (200, 100)), 0.0);
    }
}
