//! Draws every screen to bitmap files with sample data, without opening a window.
//! Debug builds only: `voltray --render <folder> [es]`.

use super::canvas::Canvas;
use super::cards::{self, Card, Subject};
use super::panel::{self, Action, Scene, View};
use super::theme::{self, Palette};
use super::tray::{self, Face, Look};
use super::icons;
use crate::config::{Config, Layout};
use crate::domain::{Store, now};
use crate::i18n::{Chip, Language};
use crate::monitor::*;
use crate::screens::Screen;
use crate::shortcuts::Shortcut;
use crate::update::Version;
use std::path::Path;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::core::Result;

pub fn render(folder: &Path, language: Language) {
    _ = std::fs::create_dir_all(folder);
    // For the icons of the sample shortcuts.
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let config = Config { language, accent: "blue".into(), ..Config::default() };
    let store = store();
    let list = Config { layout: Layout::List, compact: true, ..config.clone() };
    let light = Config { layout: Layout::List, ..config.clone() };
    let name = |en: &'static str, es: &'static str| if language == Language::Spanish { es } else { en };
    let samples = [
        (name("Files", "Archivos"), r"C:\Windows\explorer.exe"),
        (name("Calculator", "Calculadora"), r"C:\Windows\System32\calc.exe"),
        (name("Notepad", "Bloc de notas"), r"C:\Windows\System32\notepad.exe"),
        (name("Projects", "Proyectos"), r"C:\Users\Public"),
        ("Missing", r"C:\Missing"),
    ];
    let shortcuts = samples.map(|(name, path)| Shortcut { name: name.into(), path: path.into(), icon: String::new() });
    let pixels: Vec<Option<Vec<u8>>> = samples.iter().map(|(_, path)| crate::shortcuts::icon(path).ok()).collect();
    let full = Config { shortcuts: shortcuts.iter().cycle().take(8).cloned().collect(), ..config.clone() };
    let few = Config { shortcuts: shortcuts[..4].to_vec(), ..config.clone() };
    let two = [("Odyssey G40B", Some(40), false), ("UltraGear", Some(60), true), ("M27Q", None, false)]
        .map(|(name, level, unconfirmed)| Screen { id: name.into(), name: name.into(), level, unconfirmed });
    let shots = [
        ("1c-shortcuts", View::Summary, &full, true),
        ("1e-screen-help", View::ScreenHelp, &config, true),
        ("1f-unconfirmed", View::ScreenHelp, &config, true),
        ("1d-pick", View::Pick, &config, true),
        ("1-summary", View::Summary, &few, true),
        ("1b-update", View::Summary, &config, true),
        ("2-devices", View::Devices, &config, true),
        ("3-system", View::System, &config, true),
        ("4-audio", View::Audio, &config, true),
        ("5-settings", View::Settings, &config, true),
        ("6-light", View::Summary, &light, false),
        ("7-list", View::Summary, &list, true),
        ("8-settings-light", View::Settings, &list, false),
        ("8b-settings-end", View::Settings, &config, true),
    ];
    for (name, view, config, dark) in shots {
        let devices = config.arrange(&store.devices);
        let update = (name == "1b-update").then(Version::current);
        let screens = if name == "1c-shortcuts" { &two[..] } else { &two[..1] };
        let height = if view == View::Summary { panel::summary_height(config, &devices, update.is_some(), screens) } else { panel::TALL };
        let live = snapshot(language);
        let history = history();
        let scene = Scene {
            view,
            config,
            text: config.language.text(),
            palette: Palette::new(dark, theme::accent(&config.accent, dark), false),
            devices: &devices,
            live: &live,
            screens,
            help: Some(if name == "1f-unconfirmed" { (&two[1], panel::Retry::Idle) } else { (&two[2], panel::Retry::Failed) }),
            icons: &pixels,
            apps: Some(&shortcuts),
            filter: "",
            history: &history,
            hover: None,
            focus: (name == "7-list").then_some(Action::Refresh),
            rename: None,
            polling: false,
            minutes_since_poll: Some(2),
            autostart: true,
            sensor: true,
            update,
            reveal: 1.0,
            scroll: if name == "8b-settings-end" { 293.0 } else { 0.0 },
            height,
            now: now(),
        };
        let mut content = 0.0;
        shot(folder, name, height, |c| content = scene.draw(c).content);
        println!("{name}: window {height}, content {content}");
    }
    let t = config.language.text();
    let cards = [
        Card {
            subject: Subject::Device("a".into()),
            icon: icons::device(crate::domain::Kind::Mouse),
            title: (t.alert_battery)("PRO X Wireless", 18),
            detail: (t.alert_battery_left)("10 h"),
        },
        Card {
            subject: Subject::Heat(Chip::Gpu),
            icon: icons::HEAT,
            title: (t.alert_heat)(Chip::Gpu, 5, 87),
            detail: (t.alert_heat_process)("Game"),
        },
    ];
    let palette = Palette::new(true, theme::accent("blue", true), false);
    shot(folder, "9-alerts", cards::height(&cards), |c| _ = cards::draw(c, &cards, &palette, t, None));

    // Every tray state at 100%, 150% and 200% scale, on a dark and a light taskbar.
    let faces = |dark: bool| {
        let ink = if dark { 0xf2f4f6 } else { 0x1b1f24 };
        let accent = theme::accent("blue", dark);
        [
            (Face::Text("25".into()), ink),
            (Face::Text("100".into()), ink),
            (Face::Text("9".into()), theme::warn(dark)),
            (Face::Ring(75), accent),
            (Face::Ring(12), theme::warn(dark)),
            (Face::Battery(60), accent),
            (Face::Text("87°".into()), theme::warn(dark)),
            (Face::Bolt, theme::charge(dark)),
            (Face::Logo { dark }, ink),
        ]
        .map(|(face, fill)| (face, fill, ink))
    };
    let (w, h) = (448, 240);
    let icons = |dc| unsafe {
        for (row, dark) in [true, false].into_iter().enumerate() {
            let brush = CreateSolidBrush(COLORREF(if dark { 0x231f1c } else { 0xf4f1ee }));
            FillRect(dc, &RECT { left: 0, top: row as i32 * 120, right: w, bottom: row as i32 * 120 + 120 }, brush);
            for (i, (face, fill, ink)) in faces(dark).into_iter().enumerate() {
                for (n, size) in [16, 24, 32].into_iter().enumerate() {
                    let look = Look { face: face.clone(), fill, ink, size };
                    if let Some(icon) = tray::make_icon(&look) {
                        let (x, y) = (8 + 48 * i as i32, row as i32 * 120 + 6 + [0, 24, 60][n]);
                        _ = DrawIconEx(dc, x, y, icon, size, size, 0, None, DI_NORMAL);
                    }
                }
            }
        }
        Ok(())
    };
    save(folder, "9b-tray", w, h, icons);
}

fn shot(folder: &Path, name: &str, height: f32, draw: impl FnOnce(&Canvas)) {
    const SCALE: f32 = 1.5;
    let (w, h) = ((panel::WIDTH * SCALE) as i32, (height * SCALE) as i32);
    save(folder, name, w, h, |dc| {
        let canvas = Canvas::offscreen(dc, w, h, 96.0 * SCALE)?;
        draw(&canvas);
        canvas.end()
    });
}

fn save(folder: &Path, name: &str, w: i32, h: i32, draw: impl FnOnce(HDC) -> Result<()>) {
    let paint = || -> Result<Vec<u8>> {
        unsafe {
            let (dib, bits) = tray::bitmap(w, h).ok_or_else(windows::core::Error::from_thread)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, dib.into());
            draw(dc)?;
            _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            SelectObject(dc, old);
            _ = DeleteObject(dib.into());
            _ = DeleteDC(dc);
            Ok(pixels)
        }
    };
    let Ok(pixels) = paint() else { return println!("{name}: failed") };
    let mut file = b"BM".to_vec();
    for v in [54 + pixels.len() as u32, 0, 54, 40, w as u32, -h as u32, 1 | 32 << 16, 0, pixels.len() as u32, 0, 0, 0, 0] {
        file.extend(v.to_le_bytes());
    }
    file.extend(pixels);
    _ = std::fs::write(folder.join(format!("{name}.bmp")), file);
}

/// Sample devices with a day of learned battery use.
fn store() -> Store {
    let mut store = Store::default();
    let end = now();
    let hours = [2, 3, 1, 4];
    for step in (0..12u64).rev() {
        let mut readings = crate::demo::poll();
        readings.truncate(4);
        for (r, h) in readings.iter_mut().zip(hours) {
            let drift = (step * h / 2) as u8;
            r.level = if r.charging { r.level.saturating_sub(drift) } else { (r.level + drift).min(100) };
        }
        store.apply(readings, end - step * 900);
    }
    let mut old = crate::demo::poll().remove(5);
    old.id = "demo:keyboard".into();
    old.name = "MX Keys".into();
    old.level = 64;
    let mut other = Store::default();
    other.apply(vec![old], end - 3 * 86400);
    store.devices.append(&mut other.devices);
    store.apply(vec![], end);
    store
}

fn history() -> Vec<panel::Sample> {
    let cpu = [12, 15, 11, 22, 34, 28, 19, 16, 24, 41, 30, 21, 17, 14, 19, 18];
    let gpu = [4, 5, 4, 7, 12, 9, 6, 5, 8, 22, 14, 8, 6, 5, 7, 6];
    let ram = [31, 31, 32, 32, 34, 36, 36, 35, 35, 38, 38, 37, 36, 35, 35, 35];
    (0..16).map(|i| (i as f32 / 15.0, [cpu[i] as f32, gpu[i] as f32, ram[i] as f32])).collect()
}

fn snapshot(language: Language) -> Snapshot {
    let name = |en: &'static str, es: &'static str| if language == Language::Spanish { es } else { en };
    const GB: f64 = (1u64 << 30) as f64;
    let gb = |v: f64| (v * GB) as u64;
    let process = |name: &str, cpu, memory| Process { name: name.into(), cpu, memory: gb(memory) };
    let output = |name: &str, active| Output { id: name.into(), name: name.into(), active };
    let app = |name: &str, volume| AppVolume { key: name.into(), name: name.into(), volume };
    Snapshot {
        load: Load {
            cpu: 18.0,
            cpu_temperature: Some(52.0),
            ram_used: gb(11.2),
            ram_total: gb(31.9),
            gpu: Some(Gpu { load: 6.0, temperature: Some(44.0), memory_used: gb(1.9) }),
        },
        net: Some(Net { wifi: true, down: 42.6e6, up: 3.1e6, ping_ms: Some(12) }),
        processes: vec![
            process("Google Chrome", 7.2, 2.4),
            process("Discord", 3.1, 0.625),
            process("Spotify", 1.4, 0.4),
            process("Voltray", 0.2, 0.006),
        ],
        disks: vec![
            Disk { letter: 'C', label: "Windows".into(), free: gb(76.0), total: gb(931.0) },
            Disk { letter: 'D', label: name("Games", "Juegos").into(), free: gb(410.0), total: gb(931.0) },
        ],
        audio: Some(Audio {
            outputs: vec![output("HyperX Cloud Flight", true), output("Monitor", false), output(name("Speakers", "Parlantes"), false)],
            volume: 48,
            apps: vec![app("Discord", 55), app("Google Chrome", 20), app(name("Game", "Juego"), 70), app("Spotify", 35)],
            microphone: Some(Microphone { muted: false, users: vec!["Discord".into()] }),
        }),
    }
}
