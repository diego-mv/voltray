//! Sample devices for `--demo`, to try the interface without the hardware.

use crate::domain::{Kind, Part, Reading};

pub fn poll() -> Vec<Reading> {
    let device = |id: &str, name: &str, kind, level, charging| Reading {
        id: format!("demo:{id}"),
        name: name.into(),
        kind,
        level,
        charging,
        parts: vec![],
    };
    let mut earbuds = device("airpods", "AirPods Pro 2", Kind::Earbuds, 80, false);
    earbuds.parts = vec![
        Part { label: "L", level: 80, charging: false },
        Part { label: "R", level: 90, charging: false },
        Part { label: "Case", level: 40, charging: true },
    ];
    vec![
        device("mouse", "PRO X Wireless", Kind::Mouse, 27, false),
        device("headset", "HyperX Cloud Flight S", Kind::Headphones, 64, true),
        earbuds,
        device("sony", "WH-ULT900N", Kind::Headphones, 70, false),
        device("dualsense", "DualSense", Kind::Gamepad, 15, false),
        device("phone", "iPhone", Kind::Phone, 91, false),
    ]
}
