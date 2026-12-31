//! Live system, network and audio data, sampled on its own thread.

mod apps;
mod audio;
mod load;
mod network;

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub load: Load,
    pub net: Option<Net>,
    pub processes: Vec<Process>,
    pub disks: Vec<Disk>,
    pub audio: Option<Audio>,
}

#[derive(Clone, Debug, Default)]
pub struct Load {
    /// Percent.
    pub cpu: f32,
    pub cpu_temperature: Option<f32>,
    pub ram_used: u64,
    pub ram_total: u64,
    pub gpu: Option<Gpu>,
}

#[derive(Clone, Debug, Default)]
pub struct Gpu {
    /// Percent.
    pub load: f32,
    /// Celsius. Some drivers do not report it.
    pub temperature: Option<f32>,
    pub memory_used: u64,
}

#[derive(Clone, Debug)]
pub struct Net {
    pub wifi: bool,
    /// Bits per second.
    pub down: f64,
    pub up: f64,
    pub ping_ms: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Process {
    pub name: String,
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Clone, Debug)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub outputs: Vec<Output>,
    /// Percent.
    pub volume: u8,
    pub apps: Vec<AppVolume>,
    pub microphone: Option<Microphone>,
}

#[derive(Clone, Debug)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct AppVolume {
    /// Executable path; empty for Windows system sounds.
    pub key: String,
    pub name: String,
    pub volume: u8,
}

#[derive(Clone, Debug)]
pub struct Microphone {
    pub muted: bool,
    pub users: Vec<String>,
}

/// What the interface needs right now. Everything else is left unread.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Need {
    pub live: bool,
    pub net: bool,
    pub processes: bool,
    pub disks: bool,
    pub audio: bool,
}

#[derive(Debug)]
pub enum Command {
    Need(Need),
    Volume(u8),
    AppVolume(String, u8),
    Output(String),
    MuteMicrophone(bool),
}

const LIVE: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(5);

/// Runs until the command channel closes or `publish` returns false.
pub fn run(commands: Receiver<Command>, mut publish: impl FnMut(Snapshot) -> bool) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut sampler = Sampler::default();
    let mut need = Need::default();
    loop {
        if !publish(sampler.sample(need)) {
            return;
        }
        let wait = match need.live {
            // Rates need two samples, so the first real one comes quickly.
            true if sampler.warming_up(need) => Duration::from_millis(250),
            true => LIVE,
            false => IDLE,
        };
        let deadline = Instant::now() + wait;
        loop {
            let command = match commands.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match command {
                Command::Need(n) => {
                    let wake = n.live && n != need;
                    need = n;
                    if wake {
                        break;
                    }
                }
                Command::Volume(v) => audio::set_volume(v),
                Command::AppVolume(key, v) => audio::set_app_volume(&key, v),
                Command::Output(id) => {
                    audio::set_output(&id);
                    break;
                }
                Command::MuteMicrophone(m) => {
                    audio::mute_microphone(m);
                    break;
                }
            }
        }
    }
}

#[derive(Default)]
struct Sampler {
    load: load::Loads,
    net: Option<network::Meter>,
    processes: Option<apps::Processes>,
    names: apps::Names,
}

impl Sampler {
    fn sample(&mut self, need: Need) -> Snapshot {
        let load = self.load.sample();
        // Dropping the meters resets their baselines, so reopening never averages
        // over the time the panel was closed.
        let net = if need.net { self.net.get_or_insert_default().sample() } else { None };
        if !need.net {
            self.net = None;
        }
        let processes = match need.processes {
            true => self.processes.get_or_insert_default().sample(&mut self.names),
            false => vec![],
        };
        if !need.processes {
            self.processes = None;
        }
        Snapshot {
            load,
            net,
            processes,
            disks: if need.disks { apps::disks() } else { vec![] },
            audio: need.audio.then(|| audio::read(&mut self.names)).flatten(),
        }
    }

    fn warming_up(&self, need: Need) -> bool {
        need.net && self.net.as_ref().is_some_and(|n| n.samples < 2)
            || need.processes && self.processes.as_ref().is_some_and(|p| p.samples < 2)
    }
}
