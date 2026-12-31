//! The person's own programs and folders.
//!
//! Listing, choosing and opening them loads much of the Windows shell, so that runs in
//! short-lived copies of the program, `--shortcut`, that answer through their output.
//! Icons are saved as raw pixels when a shortcut is added.

use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, Result, w};

pub const MAX: usize = 11;
/// Side of the saved icons in pixels, enough for 28 at 200% scale.
pub const ICON: usize = 56;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcut {
    pub name: String,
    /// File, folder or `shell:AppsFolder\…`.
    pub path: String,
    /// File in the icon folder.
    pub icon: String,
}

fn icons() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("voltray").join("icons"))
}

impl Shortcut {
    /// Premultiplied BGRA pixels of a square of `ICON`.
    pub fn pixels(&self) -> Option<Vec<u8>> {
        std::fs::read(icons()?.join(&self.icon)).ok().filter(|p| p.len() == ICON * ICON * 4)
    }

    pub fn delete_icon(&self) {
        // Only names made by `save_icon`, in case the settings were edited by hand.
        if self.icon.ends_with(".bgra") && !self.icon.contains(['/', '\\', ':'])
            && let Some(folder) = icons()
        {
            _ = std::fs::remove_file(folder.join(&self.icon));
        }
    }
}

// In the panel. All of these block, except `open`.

fn child(args: &[&str]) -> Option<Command> {
    let mut command = Command::new(std::env::current_exe().ok()?);
    command.arg("--shortcut").args(args).creation_flags(CREATE_NO_WINDOW);
    unsafe { _ = AllowSetForegroundWindow(ASFW_ANY) };
    Some(command)
}

fn ask(args: &[&str]) -> Vec<Shortcut> {
    let output = child(args).and_then(|mut c| c.output().ok());
    output.map_or(vec![], |o| parse(&String::from_utf8_lossy(&o.stdout)))
}

/// Everything in the start menu, by name.
pub fn installed() -> Vec<Shortcut> {
    ask(&["list"])
}

/// Lets the person choose a file or a folder.
pub fn browse(folder: bool) -> Option<Shortcut> {
    ask(&[if folder { "folder" } else { "file" }]).pop()
}

/// Saves the icon of a shortcut that is about to be added.
pub fn with_icon(mut shortcut: Shortcut) -> Shortcut {
    if let Some(done) = ask(&["icon", &shortcut.path]).pop() {
        shortcut.icon = done.icon;
    }
    shortcut
}

pub fn open(path: &str) {
    if let Some(mut command) = child(&["open", path]) {
        _ = command.spawn();
    }
}

fn line(s: &Shortcut) -> String {
    [&s.path, &s.name, &s.icon].map(|f| f.replace(['\t', '\n', '\r'], " ")).join("\t")
}

fn parse(output: &str) -> Vec<Shortcut> {
    let read = |line: &str| {
        let mut fields = line.trim_end_matches('\r').split('\t').map(str::to_string);
        Some(Shortcut { path: fields.next()?, name: fields.next()?, icon: fields.next()? })
    };
    output.lines().filter_map(read).filter(|s| !s.path.is_empty()).collect()
}

/// Shortcuts whose name has every typed word.
pub fn matching<'a>(all: &'a [Shortcut], typed: &str) -> Vec<&'a Shortcut> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    all.iter()
        .filter(|s| {
            let name = s.name.to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .collect()
}

// In the child process.

pub fn serve(args: &[String]) {
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let argument = args.get(1).map_or("", String::as_str);
    let answer = match args.first().map(String::as_str) {
        Some("list") => list(),
        Some("file") => choose(false).map(|s| vec![s]),
        Some("folder") => choose(true).map(|s| vec![s]),
        Some("icon") => save_icon(argument).map(|icon| vec![Shortcut { path: argument.into(), icon, ..Default::default() }]),
        Some("open") => return launch(argument),
        _ => return,
    };
    for shortcut in answer.unwrap_or_default() {
        println!("{}", line(&shortcut));
    }
}

fn list() -> Result<Vec<Shortcut>> {
    let mut all = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            if items.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(item)] = next else { break };
            let (Ok(name), Ok(id)) = (label(&item, SIGDN_NORMALDISPLAY), label(&item, SIGDN_PARENTRELATIVEPARSING)) else {
                continue;
            };
            all.push(Shortcut { name, path: format!(r"shell:AppsFolder\{id}"), icon: String::new() });
        }
    }
    all.sort_by_key(|s| s.name.to_lowercase());
    Ok(all)
}

unsafe fn label(item: &IShellItem, kind: SIGDN) -> Result<String> {
    unsafe {
        let text = item.GetDisplayName(kind)?;
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as _));
        Ok(copy)
    }
}

fn choose(folder: bool) -> Result<Shortcut> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let kind = if folder { FOS_PICKFOLDERS } else { FOS_NODEREFERENCELINKS };
        dialog.SetOptions(dialog.GetOptions()? | kind | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT)?;
        dialog.Show(None)?;
        let item = dialog.GetResult()?;
        let name = without_extension(&label(&item, SIGDN_NORMALDISPLAY)?);
        Ok(Shortcut { name, path: label(&item, SIGDN_FILESYSPATH)?, icon: String::new() })
    }
}

fn without_extension(name: &str) -> String {
    let known = [".lnk", ".exe", ".url"].iter().find(|e| name.to_lowercase().ends_with(**e));
    known.and_then(|e| name.get(..name.len() - e.len())).unwrap_or(name).to_string()
}

fn save_icon(path: &str) -> Result<String> {
    let pixels = icon(path)?;
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    let name = format!("{:016x}.bgra", hash.finish());
    if let Some(folder) = icons() {
        _ = std::fs::create_dir_all(&folder);
        _ = std::fs::write(folder.join(&name), pixels);
    }
    Ok(name)
}

/// Premultiplied BGRA pixels, from the top.
pub fn icon(path: &str) -> Result<Vec<u8>> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let side = ICON as i32;
        let bitmap = item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY)?;
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut pixels = vec![0u8; ICON * ICON * 4];
        let dc = CreateCompatibleDC(None);
        GetDIBits(dc, bitmap, 0, ICON as u32, Some(pixels.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        _ = DeleteDC(dc);
        _ = DeleteObject(bitmap.into());
        // Old icons have no transparency and leave this channel empty.
        if pixels.chunks(4).all(|p| p[3] == 0) {
            pixels.chunks_mut(4).for_each(|p| p[3] = 255);
        }
        Ok(pixels)
    }
}

/// Windows itself reports a program or folder that no longer exists.
fn launch(path: &str) {
    let file = HSTRING::from(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // This process ends right after.
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { _ = ShellExecuteExW(&mut info) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(name: &str) -> Shortcut {
        Shortcut { name: name.into(), path: format!(r"C:\{name}"), icon: "a.bgra".into() }
    }

    #[test]
    fn answers_survive_the_pipe() {
        let all = [shortcut("Música año"), Shortcut { icon: String::new(), ..shortcut("Steam") }];
        let output: String = all.iter().map(|s| line(s) + "\r\n").collect();
        assert_eq!(parse(&output), all);
        assert_eq!(parse("\nnoise\n"), []);
    }

    #[test]
    fn finds_by_any_word() {
        let all = [shortcut("Visual Studio Code"), shortcut("Steam"), shortcut("OBS Studio")];
        let names = |typed| matching(&all, typed).iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("STUDIO"), ["Visual Studio Code", "OBS Studio"]);
        assert_eq!(names("code vis"), ["Visual Studio Code"]);
        assert_eq!(names("  ").len(), 3);
    }

    #[test]
    fn names_lose_only_program_extensions() {
        assert_eq!(without_extension("Discord.lnk"), "Discord");
        assert_eq!(without_extension("notes.txt"), "notes.txt");
        assert_eq!(without_extension("ñ.EXE"), "ñ");
    }
}
