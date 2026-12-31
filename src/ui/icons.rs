//! Line icons on a 24 by 24 grid, as SVG path data.

use crate::domain::Kind;

pub const REFRESH: &str = "M20 11a8 8 0 1 0-2.3 6.3M20 5v6h-6";
pub const SETTINGS: &str = "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5";
pub const INFO: &str = "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM12 11v5M12 8h.01";
pub const PLUS: &str = "M12 5v14M5 12h14";
pub const SEARCH: &str = "M11 4a7 7 0 1 0 0 14a7 7 0 0 0 0-14zM16 16l4.5 4.5";
pub const FILE: &str = "M6 3h8l4 4v14H6zM14 3v4h4";
pub const FOLDER: &str = "M3 6h6l2 2h10v11H3z";
pub const BOLT: &str = "M13 2L5 14h6l-1 8 8-12h-6z";
pub const HEAT: &str = "M10 13.5V5a2 2 0 0 1 4 0v8.5a4 4 0 1 1-4 0zM12 9v8";
pub const MONITOR: &str = "M3 5h18v11H3zM9 20h6M12 16v4";

/// The brand mark, on its own 1024 grid. The left arm is split between `LOGO_GAP`.
pub const LOGO: &str = "M146.3 249.3A48 48 0 0 1 189.4 180.0L281.0 180.0A48 48 0 0 1 324.8 208.2L493.8 581.7A20 20 0 0 0 530.2 581.7L699.2 208.2A48 48 0 0 1 743.0 180.0L834.6 180.0A48 48 0 0 1 877.7 249.3L593.2 823.3A48 48 0 0 1 550.2 850.0L473.8 850.0A48 48 0 0 1 430.8 823.3Z";
pub const LOGO_GAP: (f32, f32) = (393.0, 415.0);

pub fn device(kind: Kind) -> &'static str {
    match kind {
        Kind::Mouse => "M12 3a6 6 0 0 1 6 6v6a6 6 0 0 1-12 0V9a6 6 0 0 1 6-6zM12 7v3",
        Kind::Keyboard => "M4 6h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM6 10h.01M10 10h.01M14 10h.01M18 10h.01M8 14h8",
        Kind::Headphones => "M4 14v-2a8 8 0 0 1 16 0v2M4 14h3v6H5a1 1 0 0 1-1-1zM20 14h-3v6h2a1 1 0 0 0 1-1z",
        Kind::Earbuds => "M10 11V7a3 3 0 1 0-3 3h1v9h2zM14 11V7a3 3 0 1 1 3 3h-1v9h-2z",
        Kind::Gamepad => "M7 7h10a5 5 0 0 1 5 5v1.5a3.5 3.5 0 0 1-6.3 2.1L15 15H9l-.7.6A3.5 3.5 0 0 1 2 13.5V12a5 5 0 0 1 5-5zM8 9.8v3M6.5 11.3h3M15.5 12h.01M17.5 10.5h.01",
        Kind::Phone => "M8 3h8a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM11 18h2",
        Kind::Other => "M7 7.5l10 9L12 21V3l5 4.5-10 9",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Arc { radius: f32, large: bool, clockwise: bool, x: f32, y: f32 },
    Close,
}

/// Parses the subset of SVG path data that the icons use.
pub fn parse(data: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut scan = Scanner(data.as_bytes(), 0);
    let (mut x, mut y, mut start) = (0.0, 0.0, (0.0, 0.0));
    let mut command = b' ';
    while let Some(c) = scan.peek() {
        if c.is_ascii_alphabetic() {
            command = c;
            scan.1 += 1;
        }
        let (ox, oy) = if command.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        match command.to_ascii_lowercase() {
            b'm' => {
                (x, y) = (ox + scan.number(), oy + scan.number());
                start = (x, y);
                steps.push(Step::Move(x, y));
                // Further pairs after a move are lines.
                command = if command == b'm' { b'l' } else { b'L' };
            }
            b'l' => {
                (x, y) = (ox + scan.number(), oy + scan.number());
                steps.push(Step::Line(x, y));
            }
            b'h' => {
                x = ox + scan.number();
                steps.push(Step::Line(x, y));
            }
            b'v' => {
                y = oy + scan.number();
                steps.push(Step::Line(x, y));
            }
            b'a' => {
                let (radius, _, _) = (scan.number(), scan.number(), scan.number());
                let (large, clockwise) = (scan.flag(), scan.flag());
                (x, y) = (ox + scan.number(), oy + scan.number());
                steps.push(Step::Arc { radius, large, clockwise, x, y });
            }
            b'z' => {
                (x, y) = start;
                steps.push(Step::Close);
            }
            _ => break,
        }
    }
    steps
}

struct Scanner<'a>(&'a [u8], usize);

impl Scanner<'_> {
    fn peek(&mut self) -> Option<u8> {
        while matches!(self.0.get(self.1), Some(b' ' | b',')) {
            self.1 += 1;
        }
        self.0.get(self.1).copied()
    }

    fn number(&mut self) -> f32 {
        self.peek();
        let from = self.1;
        let mut dot = false;
        while let Some(c) = self.0.get(self.1) {
            match c {
                b'-' if self.1 == from => {}
                b'.' if !dot => dot = true,
                b'0'..=b'9' => {}
                _ => break,
            }
            self.1 += 1;
        }
        std::str::from_utf8(&self.0[from..self.1]).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)
    }

    fn flag(&mut self) -> bool {
        let set = self.peek() == Some(b'1');
        self.1 += 1;
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_commands_and_packed_numbers() {
        assert_eq!(
            parse("M1 2l.5-1h2v3a4 4 0 0 1-6 0zm1 1"),
            [
                Step::Move(1.0, 2.0),
                Step::Line(1.5, 1.0),
                Step::Line(3.5, 1.0),
                Step::Line(3.5, 4.0),
                Step::Arc { radius: 4.0, large: false, clockwise: true, x: -2.5, y: 4.0 },
                Step::Close,
                Step::Move(2.0, 3.0),
            ]
        );
    }

    #[test]
    fn every_icon_stays_on_its_grid() {
        let kinds = [Kind::Mouse, Kind::Keyboard, Kind::Headphones, Kind::Earbuds, Kind::Gamepad, Kind::Phone, Kind::Other];
        for data in kinds.map(device).into_iter().chain([REFRESH, SETTINGS, BOLT, HEAT, MONITOR]) {
            for step in parse(data) {
                if let Step::Move(x, y) | Step::Line(x, y) | Step::Arc { x, y, .. } = step {
                    assert!((0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y), "{data}: {x},{y}");
                }
            }
        }
    }
}
