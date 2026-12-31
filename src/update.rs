//! Looks for a newer release on GitHub.
//!
//! The request runs in a short-lived copy of the program, `--check-update`, because the
//! Windows web libraries would otherwise stay loaded in the one that lives in the tray.
//! Its exit code is the version, so nothing else from the network reaches the panel.

use std::fmt;
use windows::Win32::System::Com::Urlmon::URLOpenBlockingStreamW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

const LATEST: PCWSTR = w!("https://api.github.com/repos/diego-mv/voltray/releases/latest");
const PAGE: PCWSTR = w!("https://github.com/diego-mv/voltray/releases/latest");
const LIMIT: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo.toml has a plain version")
    }

    fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.').map(|n| n.parse::<u32>().ok().filter(|n| *n < 1024));
        let version = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }

    fn code(self) -> i32 {
        (self.0 << 20 | self.1 << 10 | self.2) as i32
    }

    fn from_code(code: i32) -> Option<Version> {
        let n = u32::try_from(code).ok().filter(|n| *n > 0)?;
        Some(Version(n >> 20, n >> 10 & 1023, n & 1023))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Latest published version, or nothing when it could not be read. Blocks.
pub fn latest() -> Option<Version> {
    let me = std::env::current_exe().ok()?;
    let status = std::process::Command::new(me).arg("--check-update").status().ok()?;
    Version::from_code(status.code()?)
}

/// Body of `--check-update`: the exit code, 0 on failure.
pub fn check() -> i32 {
    fetch().and_then(|release| published(&release)).map_or(0, Version::code)
}

/// Opens the page of the latest release in the browser.
pub fn open_page() {
    unsafe { ShellExecuteW(None, w!("open"), PAGE, None, None, SW_SHOWNORMAL) };
}

fn fetch() -> Option<String> {
    let mut stream = None;
    unsafe { URLOpenBlockingStreamW(None, LATEST, &mut stream, 0, None) }.ok()?;
    let stream = stream?;
    let mut body = Vec::new();
    let mut chunk = [0u8; 4096];
    while body.len() < LIMIT {
        let mut read = 0;
        let result = unsafe { stream.Read(chunk.as_mut_ptr() as _, chunk.len() as u32, Some(&mut read)) };
        if result.is_err() || read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
    String::from_utf8(body).ok()
}

/// Reads the tag out of GitHub's description of a release.
fn published(release: &str) -> Option<Version> {
    let (_, rest) = release.split_once("\"tag_name\"")?;
    let tag = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Version::parse(tag.split('"').next()?.strip_prefix('v')?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_published_version() {
        assert_eq!(published(r#"{"id":1,"tag_name":"v0.4.0","name":"x"}"#), Some(Version(0, 4, 0)));
        assert_eq!(published("{\n  \"tag_name\": \"v1.12.3\"\n}"), Some(Version(1, 12, 3)));
        for bad in ["", "{}", r#"{"message":"rate limit"}"#, r#"{"tag_name":"v1.2"}"#, r#"{"tag_name":"v1.2.3-beta"}"#] {
            assert_eq!(published(bad), None, "{bad}");
        }
    }

    #[test]
    fn compares_by_number_and_survives_the_exit_code() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("0.3.10") > v("0.3.9") && v("0.10.0") > v("0.9.9") && v("1.0.0") > v("0.99.99"));
        for text in ["0.3.1", "1.0.0", "12.34.1023"] {
            assert_eq!(Version::from_code(v(text).code()), Some(v(text)));
            assert_eq!(v(text).to_string(), text);
        }
        assert_eq!(Version::from_code(0), None);
        assert_eq!(Version::from_code(-1), None);
        Version::current();
    }
}
