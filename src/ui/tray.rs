//! Notification area icon, drawn in software so an idle app loads no graphics stack.


use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::{PCWSTR, w};

pub const MESSAGE: u32 = WM_APP + 1;

#[derive(Clone, PartialEq)]
pub enum Face {
    Ring(u8),
    Battery(u8),
    Text(String),
    Bolt,
    /// For a dark or a light taskbar.
    Logo { dark: bool },
}

#[derive(Clone, PartialEq)]
pub struct Look {
    pub face: Face,
    /// 0xRRGGBB for the filled part and for outlines.
    pub fill: u32,
    pub ink: u32,
    pub size: i32,
}

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    shown: Option<(Look, String)>,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Tray {
        Tray { hwnd, icon: HICON::default(), shown: None }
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
        if let Some(icon) = make_icon(&next.as_ref().unwrap().0) {
            self.icon = icon;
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

/// Drawn by the designer for each size, and stored in the program's resources.
fn logo(dark: bool, size: i32) -> Option<HICON> {
    let id = PCWSTR(if dark { 2 } else { 3 } as *const u16);
    unsafe {
        let instance = GetModuleHandleW(None).ok()?.into();
        LoadImageW(Some(instance), id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok().map(|h| HICON(h.0))
    }
}

pub fn make_icon(look: &Look) -> Option<HICON> {
    if let Face::Logo { dark } = look.face {
        return logo(dark, look.size);
    }
    let coverage = match &look.face {
        Face::Text(text) => letters(look.size, text)?,
        Face::Battery(level) => sample(look.size, |x, y| battery(x, y, *level)),
        Face::Ring(level) => sample(look.size, |x, y| ring(x, y, *level)),
        Face::Bolt => sample(look.size, bolt),
        Face::Logo { .. } => return None,
    };
    unsafe {
        let (color, bits) = bitmap(look.size, look.size)?;
        for (pixel, (fill, ink)) in std::slice::from_raw_parts_mut(bits, coverage.len()).iter_mut().zip(&coverage) {
            let ink = ink * (1.0 - fill);
            let alpha = fill + ink;
            let mix = |shift: u32| {
                let channel = |c: u32| (c >> shift & 0xff) as f32;
                let v = if alpha > 0.0 { (channel(look.fill) * fill + channel(look.ink) * ink) / alpha } else { 0.0 };
                (v as u32) << shift
            };
            *pixel = ((alpha * 255.0) as u32) << 24 | mix(16) | mix(8) | mix(0);
        }
        let mask = CreateBitmap(look.size, look.size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() };
        let icon = CreateIconIndirect(&info).ok();
        _ = DeleteObject(color.into());
        _ = DeleteObject(mask.into());
        icon
    }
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

fn bolt(x: f32, y: f32) -> (f32, f32) {
    // The charging icon of the panel, scaled up to fill the space.
    const SHAPE: [(f32, f32); 7] =
        [(0.56, 0.0), (0.12, 0.56), (0.45, 0.56), (0.39, 1.0), (0.88, 0.40), (0.55, 0.40), (0.62, 0.0)];
    let mut inside = false;
    for (i, &(x1, y1)) in SHAPE.iter().enumerate() {
        let (x2, y2) = SHAPE[(i + 1) % SHAPE.len()];
        if (y1 > y) != (y2 > y) && x < (x2 - x1) * (y - y1) / (y2 - y1) + x1 {
            inside = !inside;
        }
    }
    (inside as u8 as f32, 0.0)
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

pub unsafe fn bitmap(width: i32, height: i32) -> Option<(HBITMAP, *mut u32)> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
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
    fn tooltip_is_truncated_and_terminated() {
        let mut buf = [1u16; 4];
        copy(&mut buf, "abcdef");
        assert_eq!(buf, [97, 98, 99, 0]);
        copy(&mut buf, "ab😀");
        assert_eq!(buf[2], 0);
    }
}
