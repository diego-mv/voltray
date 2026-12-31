//! Sample data for `--demo` and for rendering the interface to files.

use crate::domain::{Kind, Link, Part, Reading, Slot};

pub fn poll() -> Vec<Reading> {
    let device = |id: &str, name: &str, kind, link, level, charging| Reading {
        id: format!("demo:{id}"),
        name: name.into(),
        kind,
        link,
        level,
        charging,
        parts: vec![],
    };
    let mut earbuds = device("airpods", "AirPods Pro 2", Kind::Earbuds, Link::Bluetooth, 80, false);
    earbuds.parts = vec![
        Part { slot: Slot::Left, level: 80, charging: false },
        Part { slot: Slot::Right, level: 90, charging: false },
        Part { slot: Slot::Case, level: 40, charging: true },
    ];
    vec![
        device("mouse", "PRO X Wireless", Kind::Mouse, Link::Receiver, 25, false),
        device("headset", "HyperX Cloud Flight", Kind::Headphones, Link::Receiver, 21, true),
        device("dualsense", "DualSense", Kind::Gamepad, Link::Cable, 75, true),
        device("phone", "iPhone", Kind::Phone, Link::Bluetooth, 91, false),
        earbuds,
        device("sony", "WH-ULT900N", Kind::Headphones, Link::Bluetooth, 10, false),
    ]
}
