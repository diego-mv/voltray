//! Small wrappers over per-user Windows settings.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR, w};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("Voltray");

fn read_dword(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut size = 4;
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, value, RRF_RT_REG_DWORD, None, Some(&mut data as *mut _ as _), Some(&mut size))
    };
    (status == ERROR_SUCCESS).then_some(data)
}

pub fn apps_use_dark() -> bool {
    read_dword(PERSONALIZE, w!("AppsUseLightTheme")) == Some(0)
}

pub fn taskbar_is_dark() -> bool {
    read_dword(PERSONALIZE, w!("SystemUsesLightTheme")) != Some(1)
}

pub fn taskbar_has_accent() -> bool {
    read_dword(PERSONALIZE, w!("ColorPrevalence")) == Some(1)
}

/// Text color of the high contrast theme as 0xRRGGBB, when one is active.
pub fn high_contrast() -> Option<u32> {
    use windows::Win32::Graphics::Gdi::{COLOR_WINDOWTEXT, GetSysColor};
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
    let mut info = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, info.cbSize, Some(&mut info as *mut _ as _), Default::default()).ok()?;
        let color = GetSysColor(COLOR_WINDOWTEXT);
        info.dwFlags.contains(HCF_HIGHCONTRASTON).then_some((color & 0xff) << 16 | (color & 0xff00) | (color >> 16 & 0xff))
    }
}

/// Windows accent color as 0xRRGGBB.
pub fn accent() -> u32 {
    // Stored as 0xAABBGGRR.
    let v = read_dword(w!(r"Software\Microsoft\Windows\DWM"), w!("AccentColor")).unwrap_or(0xffd47800);
    (v & 0xff) << 16 | (v & 0xff00) | (v >> 16 & 0xff)
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, RUN_VALUE, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let command = HSTRING::from(format!("\"{}\"", exe.display()));
            let bytes = (command.len() as u32 + 1) * 2;
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, RUN_VALUE, REG_SZ.0, Some(command.as_ptr() as _), bytes);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_VALUE);
        }
    }
}

/// Makes native context menus follow the app theme. Windows has no public API for
/// this; the uxtheme ordinals are stable since 1903 and are skipped when missing.
pub fn set_menu_theme(dark: bool) {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::PCSTR;
    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        let ordinal = |n: usize| GetProcAddress(uxtheme, PCSTR(n as *const u8));
        if let (Some(set_mode), Some(flush)) = (ordinal(135), ordinal(136)) {
            let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let flush: extern "system" fn() = std::mem::transmute(flush);
            set_mode(if dark { 2 } else { 3 });
            flush();
        }
    }
}

/// Accent shade that Windows itself uses on dark or light surfaces, as 0xRRGGBB.
pub fn accent_shade(dark: bool) -> u32 {
    // Eight RGBA colors from lightest to darkest, with the base color at index 3.
    let mut palette = [0u8; 32];
    let mut size = palette.len() as u32;
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, key, w!("AccentPalette"), RRF_RT_REG_BINARY, None, Some(palette.as_mut_ptr() as _), Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || size != 32 {
        return accent();
    }
    let shade = &palette[if dark { 1 } else { 4 } * 4..];
    (shade[0] as u32) << 16 | (shade[1] as u32) << 8 | shade[2] as u32
}

/// Unix time of the next local midnight.
pub fn next_midnight(now: u64) -> u64 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let today = t.wHour as u64 * 3600 + t.wMinute as u64 * 60 + t.wSecond as u64;
    now + 86400 - today
}
