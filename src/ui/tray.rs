//! Notification area icon, drawn in software so an idle app loads no graphics stack.

use super::theme;
use crate::sign::Sign;
use crate::system;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::{PCWSTR, w};

pub const MESSAGE: u32 = WM_APP + 1;

/// How the user wants to see a level.
pub use crate::config::TrayStyle as Style;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bar {
    /// High contrast, with the text color of the theme.
    Contrast(u32),
    Light,
    /// Painted with the accent color.
    Accent,
    Dark,
}

impl Bar {
    pub fn current() -> Bar {
        if let Some(text) = system::high_contrast() {
            Bar::Contrast(text)
        } else if !system::taskbar_is_dark() {
            Bar::Light
        } else if system::taskbar_has_accent() {
            Bar::Accent
        } else {
            Bar::Dark
        }
    }

    /// Bars where the designed colors could be lost use a single one.
    fn single(self) -> Option<u32> {
        match self {
            Bar::Contrast(text) => Some(text),
            Bar::Accent => Some(0xffffff),
            Bar::Light | Bar::Dark => None,
        }
    }

    fn pick(self, on_dark: u32, on_light: u32) -> u32 {
        self.single().unwrap_or(if self == Bar::Light { on_light } else { on_dark })
    }

    fn level(self, charging: bool) -> u32 {
        if charging { self.pick(theme::charge(true), theme::charge(false)) } else { self.pick(0x5bb0ff, 0x0063b8) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    sign: Sign,
    style: Style,
    bar: Bar,
    size: i32,
}

impl Look {
    /// Looks that share a picture are equal, so the icon only changes when it must.
    pub fn new(sign: Sign, style: Style, bar: Bar, size: i32) -> Look {
        let (sign, style) = match sign {
            Sign::Level { level, charging } if style == Style::Logo => {
                (Sign::Level { level: ((level + 2) / 5 * 5).clamp(5, 100), charging }, style)
            }
            Sign::Level { .. } => (sign, style),
            _ => (sign, Style::Logo),
        };
        Look { sign, style, bar, size }
    }
}

/// Size of a tray icon on the display that has the taskbar.
pub fn size() -> i32 {
    unsafe {
        let bar = FindWindowW(w!("Shell_TrayWnd"), None).map_or(0, |bar| GetDpiForWindow(bar));
        GetSystemMetricsForDpi(SM_CXSMICON, if bar > 0 { bar } else { GetDpiForSystem() })
    }
}

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    /// What `icon` represents.
    look: Option<Look>,
    shown: Option<(Look, String)>,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Tray {
        Tray { hwnd, icon: HICON::default(), look: None, shown: None }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uCallbackMessage: MESSAGE,
            hIcon: self.icon,
            ..Default::default()
        }
    }

    pub fn update(&mut self, look: Look, tip: String) {
        let next = Some((look, tip));
        if self.shown == next {
            return;
        }
        let old = self.icon;
        if (old.is_invalid() || self.look != Some(look))
            && let Some(icon) = make_icon(&look)
        {
            self.icon = icon;
            self.look = Some(look);
        }
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        copy(&mut data.szTip, &next.as_ref().unwrap().1);
        let added = unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() || Shell_NotifyIconW(NIM_ADD, &data).as_bool()
        };
        // Early in sign-in the taskbar may not exist yet; leaving this unset retries later.
        self.shown = next.filter(|_| added);
        if old != self.icon && !old.is_invalid() {
            unsafe { _ = DestroyIcon(old) };
        }
    }

    /// Explorer restarted and forgot every icon.
    pub fn invalidate(&mut self) {
        self.shown = None;
    }

    pub fn remove(&mut self) {
        unsafe { _ = Shell_NotifyIconW(NIM_DELETE, &self.data()) };
    }
}

/// Copies a truncated, always terminated string.
fn copy(target: &mut [u16], text: &str) {
    let mut end = 0;
    for c in text.chars() {
        if end + c.len_utf16() >= target.len() {
            break;
        }
        end += c.encode_utf16(&mut target[end..]).len();
    }
    target[end] = 0;
}

/// Designed for each size, and stored in the program's resources by `assets/tray.rc`.
fn designed(sign: Sign, light: bool, size: i32) -> Option<HICON> {
    let id = match sign {
        Sign::Empty => 0,
        Sign::Level { level, charging } => level as usize + if charging { 200 } else { 0 },
        Sign::Low(level) => level as usize + 400,
        Sign::Heat(_) => return None,
    };
    let id = PCWSTR((id + if light { 2000 } else { 1000 }) as *const u16);
    unsafe {
        let instance = GetModuleHandleW(None).ok()?.into();
        LoadImageW(Some(instance), id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok().map(|h| HICON(h.0))
    }
}

/// Repaints a designed icon with one color. The gray, empty part stays fainter.
fn repaint(icon: HICON, color: u32, size: i32) -> Option<HICON> {
    unsafe {
        let mut info = ICONINFO::default();
        let read = GetIconInfo(icon, &mut info);
        _ = DestroyIcon(icon);
        read.ok()?;
        let mut pixels = vec![0u32; (size * size) as usize];
        let mut header = header(size, size);
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, info.hbmColor, 0, size as u32, Some(pixels.as_mut_ptr() as _), &mut header, DIB_RGB_COLORS);
        _ = DeleteDC(dc);
        _ = DeleteObject(info.hbmColor.into());
        _ = DeleteObject(info.hbmMask.into());
        if lines == 0 {
            return None;
        }
        pixels.iter_mut().for_each(|p| *p = tint(*p, color));
        build(size, &pixels)
    }
}

fn tint(pixel: u32, color: u32) -> u32 {
    let [b, g, r, a] = pixel.to_le_bytes();
    let gray = r.max(g).max(b) - r.min(g).min(b) < 48;
    (if gray { a as u32 * 2 / 5 } else { a as u32 }) << 24 | color
}

pub fn make_icon(look: &Look) -> Option<HICON> {
    let Look { sign, style, bar, size } = *look;
    let warn = bar.pick(theme::warn(true), theme::warn(false));
    let (coverage, fill) = match (sign, style) {
        (Sign::Heat(degrees), _) => (digits(size, degrees, true), warn),
        (Sign::Level { level, charging }, Style::Ring) => (sample(size, |x, y| ring(x, y, level)), bar.level(charging)),
        (Sign::Level { level, charging }, Style::Battery) => (sample(size, |x, y| battery(x, y, level)), bar.level(charging)),
        (Sign::Level { level, charging }, Style::Number) => (letters(size, &level.to_string())?, bar.level(charging)),
        _ => match (designed(sign, bar == Bar::Light, size), sign) {
            (Some(icon), _) => return bar.single().map_or(Some(icon), |color| repaint(icon, color, size)),
            // A low battery that recovers can pass the last designed number.
            (None, Sign::Low(level)) => (digits(size, level as u32, false), warn),
            _ => return None,
        },
    };
    let ink = bar.pick(0xf2f4f6, 0x1b1f24);
    let pixels: Vec<u32> = coverage
        .into_iter()
        .map(|(part, rest)| {
            let rest = rest * (1.0 - part);
            let alpha = part + rest;
            let mix = |shift: u32| {
                let channel = |c: u32| (c >> shift & 0xff) as f32;
                let v = if alpha > 0.0 { (channel(fill) * part + channel(ink) * rest) / alpha } else { 0.0 };
                (v as u32) << shift
            };
            ((alpha * 255.0) as u32) << 24 | mix(16) | mix(8) | mix(0)
        })
        .collect();
    build(size, &pixels)
}

fn build(size: i32, pixels: &[u32]) -> Option<HICON> {
    unsafe {
        let (color, bits) = bitmap(size, size)?;
        std::slice::from_raw_parts_mut(bits, pixels.len()).copy_from_slice(pixels);
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() };
        let icon = CreateIconIndirect(&info).ok();
        _ = DeleteObject(color.into());
        _ = DeleteObject(mask.into());
        icon
    }
}

/// Numbers in the style of the designed ones, aligned to whole pixels.
fn digits(size: i32, number: u32, degree: bool) -> Vec<(f32, f32)> {
    // Segments of each digit: top, upper right, lower right, bottom, lower left, upper left, middle.
    const SEGMENTS: [u8; 10] = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f];
    let text = number.to_string();
    let count = text.len() as i32;
    // Three digits leave no room for the degree sign.
    let degree = degree && count < 3;
    let (w, gap) = match (count, degree) {
        (3.., _) => ((size - size / 8) / 3, size / 16),
        (_, true) => (size * 5 / 16, size / 16),
        (_, false) => (size * 7 / 16, size / 8),
    };
    let stroke = if degree { (size + 5) / 10 } else { size / 8 }.min((w - 1) / 2).max(1);
    let (h, sign) = (size * 7 / 8, size * 3 / 16);
    let total = count * (w + gap) - gap + if degree { gap + sign } else { 0 };
    let (left, top) = ((size - total) / 2, (size - h) / 2);
    let mut out = vec![(0.0, 0.0); (size * size) as usize];
    let mut paint = |x: i32, y: i32, alpha: f32| {
        if (0..size).contains(&x) && (0..size).contains(&y) {
            out[(y * size + x) as usize].0 = alpha;
        }
    };
    for (i, digit) in text.bytes().enumerate() {
        let on = |segment: u8| SEGMENTS[(digit - b'0') as usize] >> segment & 1 == 1;
        let (middle, half) = ((h - stroke) / 2, (h + stroke) / 2);
        for y in 0..h {
            for x in 0..w {
                let (l, r) = (x < stroke, x >= w - stroke);
                let lit = on(0) && y < stroke
                    || on(1) && r && y < half
                    || on(2) && r && y >= middle
                    || on(3) && y >= h - stroke
                    || on(4) && l && y >= middle
                    || on(5) && l && y < half
                    || on(6) && (middle..half).contains(&y);
                if lit {
                    let corner = (x == 0 || x == w - 1) && (y == 0 || y == h - 1);
                    paint(left + i as i32 * (w + gap) + x, top + y, if corner { 0.6 } else { 1.0 });
                }
            }
        }
    }
    if degree {
        let (x0, line) = (left + count * (w + gap), (stroke / 2).max(1));
        for y in 0..sign {
            for x in 0..sign {
                if x < line || y < line || x >= sign - line || y >= sign - line {
                    paint(x0 + x, top + y, 1.0);
                }
            }
        }
    }
    out
}

/// Anti-aliased (fill, ink) coverage per pixel for a shape defined on the unit square.
fn sample(size: i32, shape: impl Fn(f32, f32) -> (f32, f32)) -> Vec<(f32, f32)> {
    const N: i32 = 5;
    (0..size * size)
        .map(|i| {
            let mut sum = (0.0, 0.0);
            for s in 0..N * N {
                let x = ((i % size) as f32 + ((s % N) as f32 + 0.5) / N as f32) / size as f32;
                let y = ((i / size) as f32 + ((s / N) as f32 + 0.5) / N as f32) / size as f32;
                let (f, k) = shape(x, y);
                sum = (sum.0 + f, sum.1 + k);
            }
            let n = (N * N) as f32;
            (sum.0 / n, sum.1 / n)
        })
        .collect()
}

fn ring(x: f32, y: f32, level: u8) -> (f32, f32) {
    let (dx, dy) = (x - 0.5, y - 0.5);
    let radius = dx.hypot(dy);
    if !(0.29..=0.48).contains(&radius) {
        return (0.0, 0.0);
    }
    // Clockwise from the top, 0 to 1.
    let turn = dx.atan2(-dy) / std::f32::consts::TAU;
    let turn = if turn < 0.0 { turn + 1.0 } else { turn };
    if turn <= level as f32 / 100.0 { (1.0, 0.0) } else { (0.0, 0.3) }
}

fn battery(x: f32, y: f32, level: u8) -> (f32, f32) {
    let inside = |l: f32, t: f32, r: f32, b: f32| x >= l && x <= r && y >= t && y <= b;
    if inside(0.10, 0.35, 0.10 + 0.70 * level as f32 / 100.0, 0.65) {
        (1.0, 0.0)
    } else if (inside(0.0, 0.24, 0.90, 0.76) && !inside(0.065, 0.31, 0.835, 0.69)) || inside(0.92, 0.40, 1.0, 0.60) {
        (0.0, 1.0)
    } else {
        (0.0, 0.0)
    }
}

fn letters(size: i32, text: &str) -> Option<Vec<(f32, f32)>> {
    let height = if text.chars().count() > 2 { size * 5 / 8 } else { size * 7 / 8 };
    let mut text: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let (dib, bits) = bitmap(size, size)?;
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(
            -height, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY, 0, w!("Segoe UI"),
        );
        let (old_bitmap, old_font) = (SelectObject(dc, dib.into()), SelectObject(dc, font.into()));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0xffffff));
        let mut rect = RECT { left: -2, top: 0, right: size + 2, bottom: size };
        DrawTextW(dc, &mut text, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        _ = GdiFlush();
        // White on black: brightness is coverage.
        let pixels = std::slice::from_raw_parts(bits, (size * size) as usize);
        let out = pixels.iter().map(|p| ((p & 0xff) as f32 / 255.0, 0.0)).collect();
        SelectObject(dc, old_bitmap);
        SelectObject(dc, old_font);
        _ = DeleteObject(font.into());
        _ = DeleteObject(dib.into());
        _ = DeleteDC(dc);
        Some(out)
    }
}

fn header(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub unsafe fn bitmap(width: i32, height: i32) -> Option<(HBITMAP, *mut u32)> {
    let info = header(width, height);
    let mut bits: *mut c_void = std::ptr::null_mut();
    let dib = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    Some((dib, bits as *mut u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_fill_grows_with_level() {
        let filled = |level| sample(16, |x, y| ring(x, y, level)).iter().map(|c| c.0).sum::<f32>();
        assert_eq!(filled(0), 0.0);
        assert!(filled(25) < filled(50) && filled(50) < filled(100));
        assert!((filled(50) / filled(100) - 0.5).abs() < 0.05);
    }

    #[test]
    fn looks_change_only_with_the_picture() {
        let look = |level| Look::new(Sign::Level { level, charging: false }, Style::Logo, Bar::Dark, 16);
        assert_eq!(look(73), look(77));
        assert_ne!(look(77), look(78));
        assert_eq!(look(0), look(5));
        assert_eq!(look(100), look(98));
        let low = |style| Look::new(Sign::Low(18), style, Bar::Dark, 16);
        assert_eq!(low(Style::Ring), low(Style::Logo), "warnings ignore the style");
        let number = |level| Look::new(Sign::Level { level, charging: false }, Style::Number, Bar::Dark, 16);
        assert_ne!(number(73), number(74));
    }

    #[test]
    fn numbers_fit_every_size() {
        for size in [16, 20, 24, 32, 40, 48] {
            for (number, degree) in [(8, true), (88, true), (104, true), (32, false)] {
                let lit = digits(size, number, degree);
                let column = |x: i32| (0..size).any(|y| lit[(y * size + x) as usize].0 > 0.0);
                let holes = (1..size).filter(|&x| column(x - 1) && !column(x)).count();
                let expected = number.to_string().len() + (degree && number < 100) as usize;
                assert_eq!(holes + column(size - 1) as usize, expected, "{number} at {size}");
            }
        }
    }

    #[test]
    fn single_color_bars_keep_the_empty_part_faint() {
        assert_eq!(tint(0xff5bb0ff, 0xffffff), 0xffffffff);
        assert_eq!(tint(0xff6b7580, 0xffffff), 0x66ffffff);
        assert_eq!(tint(0, 0x123456) >> 24, 0);
    }

    #[test]
    fn tooltip_is_truncated_and_terminated() {
        let mut buf = [1u16; 4];
        copy(&mut buf, "abcdef");
        assert_eq!(buf, [97, 98, 99, 0]);
        copy(&mut buf, "ab😀");
        assert_eq!(buf[2], 0);
    }
}
