//! Optional processor temperature.
//!
//! Only kernel code can read it, so a small service talks to the signed PawnIO driver
//! and answers with one number over a read-only pipe. The panel never needs elevation.

mod chip;
mod install;
mod service;

pub use install::{Failure, enable, installed, remove, setup};
pub use service::serve;
use std::io::Read;

const NAME: &str = "VoltraySensor";
const PIPE: &str = r"\\.\pipe\VoltraySensor";

/// Celsius, or nothing when the sensor is not set up.
pub fn temperature() -> Option<f32> {
    let mut value = [0; 4];
    std::fs::File::open(PIPE).ok()?.read_exact(&mut value).ok()?;
    chip::plausible(f32::from_le_bytes(value))
}
