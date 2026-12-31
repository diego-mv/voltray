//! Draws the panel and records what can be clicked. Holds no window state.

use super::canvas::{Align, Canvas, Color, Rect, Weight, rgb};
use super::icons;
use super::theme::{ACCENTS, Palette, accent};
use crate::config::{Config, Layout, Theme, TrayStyle};
use crate::domain::{Device, Link, Slot};
use crate::i18n::{Language, Text};
use crate::screens::Screen;
use crate::shortcuts::{ICON, MAX, Shortcut, matching};
use crate::update::Version;
use crate::monitor::Snapshot;
use Align::{Center, Left, Right};
use Weight::{Medium, Normal, Strong};

pub const WIDTH: f32 = 460.0;
/// Height of every tab but the summary, which fits its content.
pub const TALL: f32 = 820.0;
const HEADER: f32 = 64.0;
const TABS: f32 = 41.0;
const TOP: f32 = HEADER + TABS;
const PAD: f32 = 16.0;
const INNER: f32 = WIDTH - 2.0 * PAD;
const COLUMNS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Summary,
    Devices,
    System,
    Audio,
    Settings,
    /// List of programs to add as a shortcut.
    Pick,
    /// Guide for a monitor that does not answer.
    ScreenHelp,
}

/// Second attempt to reach a monitor, from its guide.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Retry {
    #[default]
    Idle,
    Asking,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Refresh,
    Show(View),
    Device(String),
    Set(Setting),
    Slide(Slider),
    Output(String),
    MuteMicrophone(bool),
    /// Explains why a monitor cannot be controlled.
    ScreenHelp(String),
    RetryScreens,
    HideScreen,
    Shortcut(String),
    AddShortcut,
    Add(Shortcut),
    /// Choose a file, or a folder.
    Browse(bool),
    /// Opens the download page of the newer version.
    Update,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slider {
    Volume,
    App(String),
    /// Monitor id.
    Brightness(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Module {
    Batteries,
    Performance,
    Network,
    Audio,
    Brightness,
    Shortcuts,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Module(Module, bool),
    AlertAt(u8),
    HeatAt(u8),
    Theme(Theme),
    Accent(&'static str),
    Layout(Layout),
    Compact(bool),
    Transparency(bool),
    TrayStyle(TrayStyle),
    RefreshMinutes(u32),
    Language(Language),
    ShowOffline(bool),
    Autostart(bool),
    Updates(bool),
    CpuTemperature(bool),
    UnhideAll,
}

pub struct Hit {
    pub rect: Rect,
    pub action: Action,
}

impl Hit {
    /// Slider value in percent for a pointer position.
    pub fn slide(&self, x: f32) -> u8 {
        let track = self.rect.pad(KNOB, 0.0);
        ((x - track.x) / track.w * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

#[derive(Default)]
pub struct Drawn {
    /// The header first, then the scrolled content.
    pub hits: Vec<Hit>,
    pub fixed: usize,
    /// Full height of the content, including what is scrolled out.
    pub content: f32,
}

impl Drawn {
    pub fn at(&self, x: f32, y: f32) -> Option<&Hit> {
        // Content scrolled under the tabs must not be clickable through them.
        let (header, body) = self.hits.split_at(self.fixed);
        if y < TOP { header } else { body }.iter().find(|h| h.rect.contains(x, y))
    }

    /// How far to scroll so that an element is fully visible.
    pub fn scroll_to(&self, index: usize, height: f32) -> f32 {
        if index < self.fixed {
            return 0.0;
        }
        let r = self.hits[index].rect;
        if r.y < TOP + 8.0 { r.y - TOP - 8.0 } else { (r.bottom() + 8.0 - height).max(0.0) }
    }
}

const KNOB: f32 = 8.0;

/// CPU, GPU and memory percentages at a point of the last minute, 0 (old) to 1 (now).
pub type Sample = (f32, [f32; 3]);

pub struct Scene<'a> {
    pub view: View,
    pub config: &'a Config,
    pub text: &'static Text,
    pub palette: Palette,
    pub devices: &'a [Device],
    pub live: &'a Snapshot,
    pub screens: &'a [Screen],
    /// Monitor explained in `View::ScreenHelp`.
    pub help: Option<(&'a Screen, Retry)>,
    /// Pixels of each shortcut's icon.
    pub icons: &'a [Option<Vec<u8>>],
    /// Programs to choose from, once they are known.
    pub apps: Option<&'a [Shortcut]>,
    pub filter: &'a str,
    pub history: &'a [Sample],
    pub hover: Option<Action>,
    pub focus: Option<Action>,
    /// Device being renamed and its text so far.
    pub rename: Option<(&'a str, &'a str)>,
    pub polling: bool,
    pub minutes_since_poll: Option<u64>,
    pub autostart: bool,
    pub sensor: bool,
    /// Newer version that can be downloaded.
    pub update: Option<Version>,
    /// Opening animation progress, 0 to 1.
    pub reveal: f32,
    pub scroll: f32,
    pub height: f32,
    pub now: u64,
}

/// Height that shows the whole summary, matching what `Scene::summary` draws.
pub fn summary_height(config: &Config, devices: &[Device], update: bool, screens: &[Screen]) -> f32 {
    let online: Vec<&Device> = devices.iter().filter(|d| d.online).collect();
    let on = config.summary;
    let mut blocks = Vec::new();
    if on.batteries {
        blocks.push(match config.layout {
            _ if online.is_empty() => EMPTY,
            Layout::Tiles => online.chunks(COLUMNS).map(tile_height).sum::<f32>() + 8.0 * online.len().div_ceil(COLUMNS) as f32 - 8.0,
            Layout::List => 12.0 + 40.0 * online.len() as f32,
        });
    }
    if on.performance {
        blocks.push(PERFORMANCE);
    }
    if on.network {
        blocks.push(NETWORK);
    }
    if on.audio {
        blocks.push(VOLUME);
    }
    if on.brightness && !screens.is_empty() {
        blocks.push(screens_height(screens));
    }
    if on.shortcuts {
        blocks.push(shortcuts_height(config.shortcuts.len()));
    }
    if blocks.is_empty() {
        blocks.push(EMPTY);
    }
    if update {
        blocks.push(UPDATE);
    }
    TOP + 2.0 * PAD + blocks.iter().sum::<f32>() + gap(config) * (blocks.len() - 1) as f32
}

const EMPTY: f32 = 76.0;
const PERFORMANCE: f32 = 109.0;
const NETWORK: f32 = 61.0;
const VOLUME: f32 = 74.0;
const UPDATE: f32 = 52.0;
/// A monitor in the brightness section, and one that does not answer.
const SCREEN: f32 = 58.0;
const SILENT: f32 = 32.0;
/// Shortcuts in a row, and its height.
const SHORTCUTS: usize = 6;
const SHORTCUT: f32 = 66.0;

fn screen_height(screen: &Screen) -> f32 {
    if screen.level.is_some() { SCREEN } else { SILENT }
}

fn screens_height(screens: &[Screen]) -> f32 {
    16.0 + screens.iter().map(screen_height).sum::<f32>()
}

fn shortcuts_height(shortcuts: usize) -> f32 {
    // One more place, to add another.
    let places = (shortcuts + 1).min(MAX);
    if shortcuts == 0 { UPDATE } else { 12.0 + SHORTCUT * places.div_ceil(SHORTCUTS) as f32 }
}

fn gap(config: &Config) -> f32 {
    if config.compact { 8.0 } else { 14.0 }
}

/// Names wrap to a second line in a narrow tile; the row is as tall as its tallest tile.
fn tile_height(row: &[&Device]) -> f32 {
    let wraps = row.iter().any(|d| d.reading.name.chars().count() > 15);
    140.0 + if wraps { 49.0 } else { 33.0 }
}

impl Scene<'_> {
    /// Draws everything and reports the clickable areas.
    pub fn draw(&self, c: &Canvas) -> Drawn {
        let mut d = Draw { s: self, c, p: &self.palette, t: self.text, hits: vec![], y: TOP + PAD - self.scroll };
        c.begin(self.palette.background);
        c.clip(Rect::new(0.0, TOP, WIDTH, self.height - TOP));
        match self.view {
            View::Summary => d.summary(),
            View::Devices => d.devices(),
            View::System => d.system(),
            View::Audio => d.audio(),
            View::Settings => d.settings(),
            View::Pick => d.pick(),
            View::ScreenHelp => d.screen_help(),
        }
        c.unclip();
        let content = d.y + self.scroll + PAD - gap(self.config);
        let body = std::mem::take(&mut d.hits);
        d.header();
        let fixed = d.hits.len();
        d.hits.extend(body);
        Drawn { hits: d.hits, fixed, content }
    }
}

struct Draw<'a> {
    s: &'a Scene<'a>,
    c: &'a Canvas,
    p: &'a Palette,
    t: &'static Text,
    hits: Vec<Hit>,
    /// Top of the next section.
    y: f32,
}

impl Draw<'_> {
    fn header(&mut self) {
        let (c, p, t, view) = (self.c, self.p, self.t, self.s.view);
        self.logo(18.0, 27.0, 18.0);
        c.text("Voltray", Rect::new(46.0, 16.0, 140.0, 40.0), 18.0, Strong, Left, p.text);
        let status = match self.s.minutes_since_poll {
            _ if self.s.polling => t.updating.to_string(),
            Some(0) => t.just_now.to_string(),
            Some(n) => (t.minutes_ago)(n),
            None => String::new(),
        };
        c.text(&status, Rect::new(200.0, 16.0, 156.0, 40.0), 12.0, Normal, Right, p.muted);
        let open = view == View::Settings;
        let target = if open { View::Summary } else { View::Settings };
        self.icon_button(Rect::new(364.0, 16.0, 40.0, 40.0), icons::REFRESH, false, Action::Refresh);
        self.icon_button(Rect::new(408.0, 16.0, 40.0, 40.0), icons::SETTINGS, open, Action::Show(target));

        let mut x = 12.0;
        for (label, tab) in [
            (t.tab_summary, View::Summary),
            (t.devices, View::Devices),
            (t.tab_system, View::System),
            (t.tab_audio, View::Audio),
        ] {
            let current = view == tab;
            // Measured in bold, so tabs do not move when the selection changes.
            let r = Rect::new(x, HEADER, c.width(label, 14.0, Strong).ceil() + 20.0, 40.0);
            let action = Action::Show(tab);
            let color = if current || self.hovered(&action) { p.text } else { p.muted };
            c.text(label, Rect::new(r.x, r.y, r.w, 37.0), 14.0, if current { Strong } else { Normal }, Center, color);
            if current {
                c.fill(Rect::new(r.x, r.bottom() - 3.0, r.w, 3.0), 0.0, p.accent);
            }
            self.ring(r, 6.0, &action);
            self.hits.push(Hit { rect: r, action });
            x += r.w + 4.0;
        }
        c.fill(Rect::new(0.0, TOP - 1.0, WIDTH, 1.0), 0.0, p.line);
    }

    /// The mark in its own colors, `height` tall.
    fn logo(&self, x: f32, y: f32, height: f32) {
        let (left, top, tall) = (146.3, 180.0, 670.0);
        let k = height / tall;
        let (x, y) = (x - left * k, y - top * k);
        let at = |from: Rect| Rect::new(x + from.x * k, y + from.y * k, from.w * k, from.h * k);
        let (gap, end) = icons::LOGO_GAP;
        let dark = self.p.dark;
        let gray = rgb(if dark { 0x8a949f } else { 0x7a848f }, 1.0);
        let blue = rgb(if dark { 0x5bb0ff } else { 0x0063b8 }, 1.0);
        for (part, color) in [
            (Rect::new(0.0, 0.0, 512.0, gap), gray),
            (Rect::new(0.0, end, 512.0, 1024.0 - end), blue),
            (Rect::new(512.0, 0.0, 512.0, 1024.0), blue),
        ] {
            self.c.clip(at(part));
            self.c.icon(icons::LOGO, x, y, 24.0 * k, color, 0.0);
            self.c.unclip();
        }
    }

    fn hovered(&self, action: &Action) -> bool {
        self.s.hover.as_ref() == Some(action)
    }

    /// Outline of the element that has keyboard focus.
    fn ring(&self, r: Rect, radius: f32, action: &Action) {
        if self.s.focus.as_ref() == Some(action) {
            self.c.stroke(r.inset(1.0), radius, self.p.text, 2.0);
        }
    }

    fn icon_button(&mut self, r: Rect, icon: &str, pressed: bool, action: Action) {
        if pressed || self.hovered(&action) {
            self.c.fill(r, 6.0, self.p.raised);
        }
        self.c.icon(icon, r.x + 11.0, r.y + 11.0, 18.0, self.p.text, 1.8);
        self.ring(r, 6.0, &action);
        self.hits.push(Hit { rect: r, action });
    }

    fn button(&mut self, r: Rect, label: &str, primary: bool, action: Action) {
        let p = self.p;
        self.c.fill(r, 6.0, if primary { p.accent } else { p.raised });
        if self.hovered(&action) {
            self.c.stroke(r.inset(0.5), 6.0, p.muted, 1.0);
        }
        self.c.text(label, r, 14.0, Strong, Center, if primary { p.on_accent } else { p.text });
        self.ring(r, 6.0, &action);
        self.hits.push(Hit { rect: r, action });
    }

    /// Reserves the next section and draws its background.
    fn card(&mut self, height: f32) -> Rect {
        let r = self.section(height);
        self.c.fill(r, 8.0, self.p.card);
        r
    }

    fn section(&mut self, height: f32) -> Rect {
        let r = Rect::new(PAD, self.y, INNER, height);
        self.y += height + gap(self.s.config);
        r
    }

    fn message(&mut self, title: &str, detail: &str) {
        let r = self.card(EMPTY);
        let y = if detail.is_empty() { r.y + 28.0 } else { r.y + 18.0 };
        self.c.text(title, Rect::new(r.x, y, r.w, 20.0), 14.0, Medium, Center, self.p.text);
        self.c.text(detail, Rect::new(r.x, y + 22.0, r.w, 17.0), 12.0, Normal, Center, self.p.muted);
    }

    fn no_devices(&mut self) {
        let t = self.t;
        let (title, detail) =
            if self.s.polling { (t.searching, t.searching_detail) } else { (t.none_found, t.none_found_detail) };
        self.message(title, detail);
    }

    fn bar(&self, r: Rect, fraction: f32, color: Color) {
        let radius = r.h / 2.0;
        self.c.fill(r, radius, self.p.raised);
        let w = r.w * fraction.clamp(0.0, 1.0);
        if w > 0.5 {
            self.c.fill(Rect::new(r.x, r.y, w.max(r.h), r.h), radius, color);
        }
    }

    fn level_color(&self, d: &Device) -> Color {
        if d.reading.charging {
            self.p.charge
        } else if d.reading.level <= self.s.config.alert_at {
            self.p.warn
        } else {
            self.p.accent
        }
    }

    fn level(&self, d: &Device) -> f32 {
        d.reading.level as f32 / 100.0 * self.s.reveal
    }

    // Summary

    fn summary(&mut self) {
        let on = self.s.config.summary;
        if let Some(version) = self.s.update {
            self.update(version);
        }
        if on.batteries {
            let online: Vec<&Device> = self.s.devices.iter().filter(|d| d.online).collect();
            match self.s.config.layout {
                _ if online.is_empty() => self.no_devices(),
                Layout::Tiles => self.tiles(&online),
                Layout::List => self.list(&online),
            }
        }
        if on.performance {
            self.performance();
        }
        if on.network {
            self.network();
        }
        if on.audio {
            self.volume();
        }
        let brightness = on.brightness && !self.s.screens.is_empty();
        if brightness {
            self.brightness();
        }
        if on.shortcuts {
            self.shortcuts();
        }
        if !(on.batteries || on.performance || on.network || on.audio || brightness || on.shortcuts) {
            self.message(self.t.summary_empty, "");
        }
    }

    fn update(&mut self, version: Version) {
        let r = self.card(UPDATE);
        self.offer(r, &(self.t.update_available)(&version.to_string()), self.t.download, true, Action::Update);
    }

    /// A line of text with a button.
    fn offer(&mut self, r: Rect, text: &str, label: &str, primary: bool, action: Action) {
        let w = self.c.width(label, 14.0, Strong).ceil() + 28.0;
        let line = Rect::new(r.x + 14.0, r.y, r.w - w - 34.0, r.h);
        self.c.text(text, line, 14.0, Medium, Left, self.p.text);
        self.button(Rect::new(r.right() - w - 10.0, r.y + 10.0, w, 32.0), label, primary, action);
    }

    fn tiles(&mut self, online: &[&Device]) {
        let (c, p) = (self.c, self.p);
        let w = (INNER - 8.0 * (COLUMNS - 1) as f32) / COLUMNS as f32;
        for row in online.chunks(COLUMNS) {
            let height = tile_height(row);
            for (i, d) in row.iter().enumerate() {
                let r = Rect::new(PAD + (w + 8.0) * i as f32, self.y, w, 132.0);
                let action = Action::Device(d.reading.id.clone());
                c.fill(r, 8.0, p.card);
                if self.hovered(&action) {
                    c.stroke(r.inset(0.5), 8.0, p.raised, 1.0);
                }
                c.icon(icons::device(d.reading.kind), r.x + 12.0, r.y + 12.0, 24.0, p.text, 1.6);
                if d.reading.charging {
                    c.icon(icons::BOLT, r.x + 40.0, r.y + 16.0, 16.0, p.charge, 0.0);
                }
                let number = d.reading.level.to_string();
                let baseline = r.bottom() - 40.0;
                c.text(&number, Rect::new(r.x + 12.0, baseline, 60.0, 30.0), 26.0, Strong, Left, p.text);
                let after = r.x + 12.0 + c.width(&number, 26.0, Strong);
                c.text("%", Rect::new(after, baseline + 5.0, 20.0, 24.0), 14.0, Medium, Left, p.text);

                let gauge = Rect::new(r.right() - 24.0, r.y + 12.0, 12.0, 108.0);
                c.fill(gauge, 4.0, p.raised);
                let fill = gauge.h * self.level(d);
                c.fill(Rect::new(gauge.x, gauge.bottom() - fill, gauge.w, fill), fill.min(4.0), self.level_color(d));

                let name = Rect::new(r.x, r.bottom() + 8.0, r.w, 33.0);
                let used = c.paragraph(&d.reading.name, name, 12.0, Medium, p.text).clamp(16.0, 33.0);
                let eta = Rect::new(r.x, name.y + used, r.w, 16.0);
                c.text(&self.short_eta(d), eta, 12.0, Normal, Left, p.muted);
                self.ring(r, 8.0, &action);
                self.hits.push(Hit { rect: Rect { h: height, ..r }, action });
            }
            self.y += height + 8.0;
        }
        self.y += gap(self.s.config) - 8.0;
    }

    fn list(&mut self, online: &[&Device]) {
        let (c, p) = (self.c, self.p);
        let card = self.card(12.0 + 40.0 * online.len() as f32);
        for (i, d) in online.iter().enumerate() {
            let r = Rect::new(card.x + 14.0, card.y + 6.0 + 40.0 * i as f32, card.w - 28.0, 40.0);
            let action = Action::Device(d.reading.id.clone());
            let color = if self.hovered(&action) { p.accent } else { p.text };
            c.icon(icons::device(d.reading.kind), r.x, r.y + 10.0, 20.0, color, 1.6);
            c.text(&d.reading.name, Rect::new(r.x + 34.0, r.y, r.w - 192.0, r.h), 14.0, Normal, Left, color);
            if d.reading.charging {
                c.icon(icons::BOLT, r.right() - 174.0, r.y + 13.0, 14.0, p.charge, 0.0);
            }
            self.bar(Rect::new(r.right() - 146.0, r.y + 17.0, 90.0, 6.0), self.level(d), self.level_color(d));
            c.text(&format!("{}%", d.reading.level), r, 14.0, Strong, Right, p.text);
            self.ring(Rect::new(r.x - 8.0, r.y, r.w + 16.0, r.h), 6.0, &action);
            self.hits.push(Hit { rect: r, action });
        }
    }

    fn performance(&mut self) {
        let (c, p, load) = (self.c, self.p, &self.s.live.load);
        let r = self.card(PERFORMANCE);
        let mut cells = vec![("CPU", degrees(load.cpu_temperature), percent(load.cpu), 0)];
        if let Some(gpu) = &load.gpu {
            cells.push(("GPU", degrees(gpu.temperature), percent(gpu.load), 1));
        }
        let used = load.ram_used as f32 * 100.0 / load.ram_total.max(1) as f32;
        cells.push(("RAM", percent(used), self.bytes(load.ram_used), 2));
        let w = r.w / cells.len() as f32;
        for (i, (label, side, value, series)) in cells.into_iter().enumerate() {
            let cell = Rect::new(r.x + w * i as f32 + 14.0, r.y + 14.0, w - 28.0, r.h - 28.0);
            if i > 0 {
                c.fill(Rect::new(cell.x - 14.0, cell.y, 1.0, cell.h), 0.0, p.line);
            }
            let top = Rect { h: 17.0, ..cell };
            c.text(label, top, 12.0, Normal, Left, p.muted);
            c.text(&side, top, 12.0, Normal, Right, p.muted);
            c.text(&value, Rect::new(cell.x, cell.y + 21.0, cell.w, 28.0), 20.0, Strong, Left, p.text);
            self.chart(Rect::new(cell.x, cell.y + 53.0, cell.w, 28.0), series, 1.6);
        }
    }

    fn chart(&self, r: Rect, series: usize, width: f32) {
        let points: Vec<(f32, f32)> = self
            .s
            .history
            .iter()
            .map(|(at, values)| (r.x + r.w * at, r.bottom() - 1.0 - values[series].clamp(0.0, 100.0) / 100.0 * (r.h - 2.0)))
            .collect();
        self.c.polyline(&points, self.p.accent, width);
    }

    fn network(&mut self) {
        let (c, p, t) = (self.c, self.p, self.t);
        let r = self.card(NETWORK).pad(14.0, 12.0);
        let Some(net) = &self.s.live.net else {
            c.text(t.offline_network, r, 14.0, Medium, Left, p.muted);
            return;
        };
        c.text(if net.wifi { "Wi-Fi" } else { "Ethernet" }, Rect::new(r.x, r.y, 120.0, 20.0), 14.0, Medium, Left, p.text);
        let ping = net.ping_ms.map_or("Ping —".to_string(), |ms| format!("Ping {ms} ms"));
        c.text(&ping, Rect::new(r.x, r.y + 20.0, 120.0, 17.0), 12.0, Normal, Left, p.muted);
        let mut right = r.right();
        for (label, value) in [(t.up, net.up), (t.down, net.down)] {
            let value = self.rate(value);
            let w = c.width(&value, 14.0, Strong);
            c.text(&value, Rect::new(right - w - 2.0, r.y, w + 2.0, r.h), 14.0, Strong, Right, p.text);
            let label_w = c.width(label, 14.0, Normal);
            right -= w + 6.0 + label_w;
            c.text(label, Rect::new(right, r.y, label_w + 2.0, r.h), 14.0, Normal, Left, p.muted);
            right -= 20.0;
        }
    }

    fn volume(&mut self) {
        let (c, p) = (self.c, self.p);
        let r = self.card(VOLUME).pad(14.0, 12.0);
        let line = Rect { h: 20.0, ..r };
        let Some(audio) = &self.s.live.audio else {
            c.text(self.t.no_output, r, 14.0, Medium, Left, p.muted);
            return;
        };
        let name = audio.outputs.iter().find(|o| o.active).map_or("", |o| o.name.as_str());
        c.text(name, Rect { w: line.w - 50.0, ..line }, 14.0, Medium, Left, p.text);
        c.text(&format!("{}%", audio.volume), line, 14.0, Normal, Right, p.muted);
        self.slider(Rect::new(r.x, r.y + 26.0, r.w, 24.0), audio.volume, Slider::Volume);
    }

    fn brightness(&mut self) {
        let (c, p, t) = (self.c, self.p, self.t);
        let r = self.card(screens_height(self.s.screens)).pad(14.0, 12.0);
        let mut y = r.y;
        for screen in self.s.screens {
            let line = Rect { y, h: 20.0, ..r };
            y += screen_height(screen);
            let name = if screen.name.is_empty() { t.brightness.to_string() } else { (t.brightness_of)(&screen.name) };
            let Some(level) = screen.level else {
                let action = Action::ScreenHelp(screen.id.clone());
                let color = if self.hovered(&action) { p.text } else { p.muted };
                c.text(&name, Rect { w: line.w - 130.0, ..line }, 14.0, Medium, Left, p.muted);
                c.text(t.no_answer, Rect { w: line.w - 26.0, ..line }, 14.0, Normal, Right, color);
                c.icon(icons::INFO, line.right() - 18.0, y - SILENT + 1.0, 18.0, color, 1.8);
                let hit = line.pad(-8.0, -5.0);
                self.ring(hit, 6.0, &action);
                self.hits.push(Hit { rect: hit, action });
                continue;
            };
            c.text(&name, Rect { w: line.w - 80.0, ..line }, 14.0, Medium, Left, p.text);
            let mut end = line;
            if screen.unconfirmed {
                let hit = Rect::new(line.right() - 22.0, line.y - 4.0, 28.0, 28.0);
                let action = Action::ScreenHelp(screen.id.clone());
                let color = if self.hovered(&action) { p.text } else { p.muted };
                c.icon(icons::INFO, line.right() - 18.0, line.y + 1.0, 18.0, color, 1.8);
                self.ring(hit, 6.0, &action);
                self.hits.push(Hit { rect: hit, action });
                end.w -= 26.0;
            }
            c.text(&format!("{level}%"), end, 14.0, Normal, Right, p.muted);
            self.slider(Rect::new(r.x, line.y + 26.0, r.w, 24.0), level, Slider::Brightness(screen.id.clone()));
        }
    }

    /// How to let the PC control a monitor that does not answer.
    fn screen_help(&mut self) {
        let (c, p, t) = (self.c, self.p, self.t);
        let Some((screen, retry)) = self.s.help else { return };
        let name = if screen.name.is_empty() { "monitor" } else { &screen.name };
        let (title, why, steps, tip) = if screen.level.is_some() {
            (t.unconfirmed_help, t.unconfirmed_why, t.unconfirmed_steps, t.unconfirmed_tip)
        } else {
            (t.screen_help, t.screen_why, t.screen_steps, t.screen_tip)
        };
        let r = Rect::new(PAD, self.y, INNER, 400.0);
        let mut y = r.y + 4.0;
        y += c.paragraph(&title(name), Rect { y, ..r }, 16.0, Strong, p.text) + 8.0;
        y += c.paragraph(why, Rect { y, ..r }, 14.0, Normal, p.muted) + 18.0;
        for (i, step) in steps.into_iter().enumerate() {
            let dot = Rect::new(r.x, y - 2.0, 24.0, 24.0);
            c.fill(dot, 12.0, p.raised);
            c.text(&(i + 1).to_string(), dot, 13.0, Strong, Center, p.text);
            y += c.paragraph(step, Rect::new(r.x + 36.0, y, r.w - 36.0, 100.0), 14.0, Normal, p.text) + 14.0;
        }
        y += c.paragraph(tip, Rect { y: y + 4.0, ..r }, 13.0, Normal, p.muted) + 22.0;
        let mut x = r.x;
        if screen.level.is_none() {
            let w = c.width(t.retry, 14.0, Strong).ceil() + 32.0;
            self.button(Rect::new(x, y, w, 36.0), t.retry, true, Action::RetryScreens);
            x += w + 8.0;
        }
        let hide = c.width(t.hide_screen, 14.0, Strong).ceil() + 32.0;
        self.button(Rect::new(x, y, hide, 36.0), t.hide_screen, false, Action::HideScreen);
        let status = match retry {
            _ if screen.level.is_some() => "",
            Retry::Idle => "",
            Retry::Asking => t.retrying,
            Retry::Failed => t.retry_failed,
        };
        c.text(status, Rect::new(r.x, y + 44.0, r.w, 20.0), 13.0, Normal, Left, if retry == Retry::Failed { p.warn } else { p.muted });
        self.y = y + 64.0 + gap(self.s.config);
    }

    fn shortcuts(&mut self) {
        let (c, p, t) = (self.c, self.p, self.t);
        let all = &self.s.config.shortcuts;
        let r = self.card(shortcuts_height(all.len()));
        if all.is_empty() {
            return self.offer(r, t.shortcuts_empty, t.add, false, Action::AddShortcut);
        }
        let w = (r.w - 12.0) / SHORTCUTS as f32;
        let cell = |i: usize| Rect::new(r.x + 6.0 + w * (i % SHORTCUTS) as f32, r.y + 6.0 + SHORTCUT * (i / SHORTCUTS) as f32, w, SHORTCUT);
        for (i, shortcut) in all.iter().enumerate() {
            let o = self.cell(cell(i), &shortcut.name, Action::Shortcut(shortcut.path.clone()));
            match self.s.icons.get(i) {
                Some(Some(pixels)) => c.image(pixels, ICON as u32, o),
                _ => c.icon(icons::FILE, o.x, o.y, o.w, p.muted, 1.5),
            }
        }
        if all.len() < MAX {
            let o = self.cell(cell(all.len()), t.add, Action::AddShortcut);
            c.icon(icons::PLUS, o.x + 3.0, o.y + 3.0, 22.0, p.muted, 1.8);
        }
    }

    /// Background and caption of a shortcut. Returns the place for its icon.
    fn cell(&mut self, r: Rect, caption: &str, action: Action) -> Rect {
        let (c, p) = (self.c, self.p);
        let hovered = self.hovered(&action);
        if hovered {
            c.fill(r.inset(2.0), 6.0, p.raised);
        }
        let color = if hovered { p.text } else { p.muted };
        c.text(caption, Rect::new(r.x + 5.0, r.y + 42.0, r.w - 10.0, 18.0), 11.0, Normal, Center, color);
        self.ring(r.inset(1.0), 6.0, &action);
        self.hits.push(Hit { rect: r, action });
        Rect::new(r.x + (r.w - 28.0) / 2.0, r.y + 10.0, 28.0, 28.0)
    }

    // Choosing a shortcut

    fn pick(&mut self) {
        let (c, p, t) = (self.c, self.p, self.t);
        let r = self.card(44.0);
        c.stroke(r.inset(0.5), 8.0, p.accent, 1.0);
        c.icon(icons::SEARCH, r.x + 14.0, r.y + 13.0, 18.0, p.muted, 1.8);
        let field = Rect::new(r.x + 42.0, r.y, r.w - 56.0, r.h);
        if self.s.filter.is_empty() {
            c.text(t.search_apps, field, 14.0, Normal, Left, p.muted);
        } else {
            c.text(self.s.filter, field, 14.0, Normal, Left, p.text);
            let end = field.x + c.width(self.s.filter, 14.0, Normal).min(field.w) + 1.0;
            c.fill(Rect::new(end, r.y + 13.0, 1.0, 18.0), 0.0, p.text);
        }
        if self.s.filter.is_empty() {
            let r = self.card(84.0);
            self.row(Rect { h: 42.0, ..r }, t.browse_file, Some(icons::FILE), Action::Browse(false));
            self.row(Rect { y: r.y + 42.0, h: 42.0, ..r }, t.browse_folder, Some(icons::FOLDER), Action::Browse(true));
        }
        let Some(apps) = self.s.apps else { return self.message(t.loading_apps, "") };
        let found = matching(apps, self.s.filter);
        if found.is_empty() {
            return self.message(t.no_apps, "");
        }
        let r = self.card(38.0 * found.len() as f32);
        for (i, app) in found.into_iter().enumerate() {
            self.row(Rect { y: r.y + 38.0 * i as f32, h: 38.0, ..r }, &app.name, None, Action::Add(app.clone()));
        }
    }

    fn row(&mut self, r: Rect, label: &str, icon: Option<&str>, action: Action) {
        let (c, p) = (self.c, self.p);
        // The list of apps is long; what is scrolled out only needs to be reachable.
        if r.bottom() > TOP && r.y < self.s.height {
            if self.hovered(&action) {
                c.fill(r.inset(2.0), 6.0, p.raised);
            }
            let mut text = r.pad(14.0, 0.0);
            if let Some(icon) = icon {
                c.icon(icon, text.x, r.y + (r.h - 18.0) / 2.0, 18.0, p.muted, 1.8);
                text = Rect { x: text.x + 28.0, w: text.w - 28.0, ..text };
            }
            c.text(label, text, 14.0, Normal, Left, p.text);
            self.ring(r, 6.0, &action);
        }
        self.hits.push(Hit { rect: r, action });
    }

    fn slider(&mut self, r: Rect, value: u8, slider: Slider) {
        let (c, p) = (self.c, self.p);
        let action = Action::Slide(slider);
        let hit = Hit { rect: r, action };
        let at = r.x + KNOB + (r.w - 2.0 * KNOB) * value as f32 / 100.0;
        let track = Rect::new(r.x, r.y + r.h / 2.0 - 3.0, r.w, 6.0);
        c.fill(track, 3.0, p.raised);
        c.fill(Rect { w: at - r.x, ..track }, 3.0, p.accent);
        let radius = if self.hovered(&hit.action) { KNOB + 1.0 } else { KNOB };
        let middle = r.y + r.h / 2.0;
        c.fill(Rect::new(at - radius, middle - radius, 2.0 * radius, 2.0 * radius), radius, p.accent);
        if self.s.focus.as_ref() == Some(&hit.action) {
            c.stroke(Rect::new(at - 11.0, middle - 11.0, 22.0, 22.0), 11.0, p.text, 2.0);
        }
        self.hits.push(hit);
    }

    // Devices

    fn devices(&mut self) {
        if self.s.devices.is_empty() {
            return self.no_devices();
        }
        for d in self.s.devices.iter().filter(|d| d.online) {
            self.device(d);
        }
        for d in self.s.devices.iter().filter(|d| !d.online) {
            self.offline(d);
        }
    }

    fn device(&mut self, d: &Device) {
        let (c, p, t) = (self.c, self.p, self.t);
        let card = self.card(115.0);
        let action = Action::Device(d.reading.id.clone());
        if self.hovered(&action) {
            c.stroke(card.inset(0.5), 8.0, p.raised, 1.0);
        }
        let r = card.inset(14.0);
        c.icon(icons::device(d.reading.kind), r.x, r.y + 6.0, 26.0, p.text, 1.5);
        let text = Rect::new(r.x + 38.0, r.y, r.w - 138.0, 20.0);
        self.name(d, text);
        c.text(&self.connection(d), Rect::new(text.x, r.y + 20.0, text.w, 17.0), 12.0, Normal, Left, p.muted);
        let level = format!("{}%", d.reading.level);
        if d.reading.charging {
            let x = r.right() - c.width(&level, 24.0, Strong) - 28.0;
            c.icon(icons::BOLT, x, r.y + 11.0, 16.0, p.charge, 0.0);
        }
        c.text(&level, Rect { h: 38.0, ..r }, 24.0, Strong, Right, p.text);
        self.bar(Rect::new(r.x, r.y + 50.0, r.w, 8.0), self.level(d), self.level_color(d));
        let foot = Rect::new(r.x, r.y + 70.0, r.w, 17.0);
        c.text(&self.long_eta(d), Rect { w: r.w - 110.0, ..foot }, 12.0, Normal, Left, p.muted);
        let alert = if self.s.config.alert_at == 0 { t.no_alert.into() } else { (t.alert_at)(self.s.config.alert_at) };
        c.text(&alert, foot, 12.0, Normal, Right, p.muted);
        self.ring(card, 8.0, &action);
        self.hits.push(Hit { rect: card, action });
    }

    fn offline(&mut self, d: &Device) {
        let (c, p) = (self.c, self.p);
        let card = self.section(61.0);
        let action = Action::Device(d.reading.id.clone());
        c.stroke(card.inset(0.5), 8.0, if self.hovered(&action) { p.muted } else { p.line }, 1.0);
        let r = card.pad(14.0, 12.0);
        self.name(d, Rect::new(r.x, r.y, r.w - 60.0, 20.0));
        let since = self.duration((self.s.now.saturating_sub(d.seen) / 60) as u32);
        let line = Rect::new(r.x, r.y + 20.0, r.w - 60.0, 17.0);
        c.text(&(self.t.offline_since)(&since), line, 12.0, Normal, Left, p.muted);
        c.text(&format!("{}%", d.reading.level), r, 14.0, Normal, Right, p.muted);
        self.ring(card, 8.0, &action);
        self.hits.push(Hit { rect: card, action });
    }

    fn name(&self, d: &Device, r: Rect) {
        let (c, p) = (self.c, self.p);
        let Some((_, text)) = self.s.rename.filter(|(id, _)| *id == d.reading.id) else {
            c.text(&d.reading.name, r, 14.0, Strong, Left, p.text);
            return;
        };
        c.fill(Rect::new(r.x - 4.0, r.y - 1.0, r.w + 8.0, r.h + 2.0), 4.0, p.raised);
        c.fill(Rect::new(r.x - 4.0, r.bottom(), r.w + 8.0, 1.5), 0.0, p.accent);
        // Keep the end of long names, where the typing happens, in view.
        let mut start = 0;
        while c.width(&text[start..], 14.0, Normal) > r.w - 4.0 {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
        c.text(&text[start..], r, 14.0, Normal, Left, p.text);
        let caret = r.x + c.width(&text[start..], 14.0, Normal) + 1.0;
        c.fill(Rect::new(caret, r.y + 2.0, 1.0, r.h - 4.0), 0.0, p.text);
    }

    fn connection(&self, d: &Device) -> String {
        let t = self.t;
        let mut out = match d.reading.link {
            Link::Receiver => t.receiver,
            Link::Cable => t.cable,
            Link::Bluetooth => "Bluetooth",
        }
        .to_string();
        for part in &d.reading.parts {
            let slot = match part.slot {
                Slot::Left => t.left,
                Slot::Right => t.right,
                Slot::Case => t.case,
            };
            out += &format!("   {slot} {}%", part.level);
        }
        out
    }

    fn short_eta(&self, d: &Device) -> String {
        let t = self.t;
        match (d.reading.charging, d.minutes_left()) {
            (true, _) if d.reading.level >= 100 => t.full.into(),
            (true, Some(m)) => (t.full_in)(&self.duration(m)),
            (true, None) => t.charging.into(),
            (false, Some(m)) => self.duration(m),
            (false, None) => t.learning.into(),
        }
    }

    fn long_eta(&self, d: &Device) -> String {
        let t = self.t;
        match (d.reading.charging, d.minutes_left()) {
            (true, _) if d.reading.level >= 100 => t.full.into(),
            (true, Some(m)) => (t.charging_detail)(&self.duration(m)),
            (true, None) => t.charging.into(),
            (false, Some(m)) => (t.left_detail)(&self.duration(m)),
            (false, None) => t.learning_detail.into(),
        }
    }

    fn duration(&self, minutes: u32) -> String {
        duration(self.t, minutes)
    }

    // System

    fn system(&mut self) {
        let (t, load) = (self.t, &self.s.live.load);
        let note = load.cpu_temperature.map(|c| format!("{c:.0} °C")).unwrap_or_default();
        self.stat(t.processor, &percent(load.cpu), &note, 0);
        if let Some(gpu) = &load.gpu {
            let mut note = gpu.temperature.map(|c| format!("{c:.0} °C, ")).unwrap_or_default();
            note += &format!("{} VRAM", self.bytes(gpu.memory_used));
            self.stat(t.graphics, &percent(gpu.load), &note, 1);
        }
        let total = (t.memory_of)(&format!("{:.0} GB", load.ram_total as f64 / GB));
        self.stat(t.memory, &self.bytes(load.ram_used), &total, 2);
        self.processes();
        self.disks();
    }

    fn stat(&mut self, label: &str, value: &str, note: &str, series: usize) {
        let (c, p) = (self.c, self.p);
        let r = self.card(88.0).pad(14.0, 12.0);
        c.text(label, Rect::new(r.x, r.y, 140.0, 17.0), 12.0, Normal, Left, p.muted);
        c.text(value, Rect::new(r.x, r.y + 17.0, 140.0, 30.0), 24.0, Strong, Left, p.text);
        c.text(note, Rect::new(r.x, r.y + 47.0, 144.0, 17.0), 12.0, Normal, Left, p.muted);
        let chart = Rect::new(r.x + 148.0, r.y, r.w - 148.0, 64.0);
        for y in [chart.y + chart.h / 2.0, chart.bottom() - 1.0] {
            c.fill(Rect::new(chart.x, y, chart.w, 1.0), 0.0, p.line);
        }
        self.chart(chart, series, 1.8);
    }

    fn processes(&mut self) {
        let (c, p, list) = (self.c, self.p, &self.s.live.processes);
        // Four rows even before the first measurement, so the disks below stay put.
        let r = self.card(50.0 + 30.0 * list.len().max(4) as f32).pad(14.0, 12.0);
        c.text(self.t.top_processes, Rect { h: 20.0, ..r }, 14.0, Strong, Left, p.text);
        for (i, process) in list.iter().enumerate() {
            let row = Rect::new(r.x, r.y + 26.0 + 30.0 * i as f32, r.w, 30.0);
            c.text(&process.name, Rect { w: r.w - 158.0, ..row }, 14.0, Normal, Left, p.text);
            let cpu = decimal(self.t, process.cpu as f64, 1) + "%";
            c.text(&cpu, Rect { w: r.w - 80.0, ..row }, 14.0, Normal, Right, p.text);
            c.text(&self.bytes(process.memory), row, 14.0, Normal, Right, p.muted);
        }
    }

    fn disks(&mut self) {
        let (c, p, disks) = (self.c, self.p, &self.s.live.disks);
        if disks.is_empty() {
            return;
        }
        let r = self.card(44.0 + 46.0 * disks.len() as f32).pad(14.0, 12.0);
        c.text(self.t.disks, Rect { h: 20.0, ..r }, 14.0, Strong, Left, p.text);
        for (i, d) in disks.iter().enumerate() {
            let row = Rect::new(r.x, r.y + 32.0 + 46.0 * i as f32, r.w, 20.0);
            c.text(format!("{}: {}", d.letter, d.label).trim_end(), Rect { w: 180.0, ..row }, 14.0, Normal, Left, p.text);
            let free = (self.t.disk_free)(&format!("{:.0} GB", d.free as f64 / GB), &format!("{:.0} GB", d.total as f64 / GB));
            c.text(&free, row, 14.0, Normal, Right, p.muted);
            let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
            let color = if used >= 0.9 { p.warn } else { p.accent };
            self.bar(Rect::new(row.x, row.y + 26.0, row.w, 8.0), used, color);
        }
    }

    // Audio

    fn audio(&mut self) {
        let (c, p, t) = (self.c, self.p, self.t);
        let Some(audio) = &self.s.live.audio else {
            return self.message(t.no_output, "");
        };
        c.text(t.output, Rect::new(PAD, self.y, INNER, 20.0), 14.0, Strong, Left, p.text);
        self.y += 28.0;
        for output in &audio.outputs {
            let r = Rect::new(PAD, self.y, INNER, 48.0);
            let action = Action::Output(output.id.clone());
            c.fill(r, 8.0, p.card);
            if output.active || self.hovered(&action) {
                c.stroke(r.inset(0.5), 8.0, if output.active { p.accent } else { p.raised }, 1.0);
            }
            let text = r.pad(14.0, 0.0);
            let weight = if output.active { Strong } else { Normal };
            c.text(&output.name, Rect { w: text.w - 60.0, ..text }, 14.0, weight, Left, p.text);
            if output.active {
                c.text(t.in_use, text, 12.0, Normal, Right, p.muted);
            }
            self.ring(r, 8.0, &action);
            self.hits.push(Hit { rect: r, action });
            self.y += 56.0;
        }
        self.y += gap(self.s.config) - 8.0;

        let r = self.card(48.0 + 38.0 * audio.apps.len().max(1) as f32).inset(14.0);
        c.text(t.app_volume, Rect { h: 20.0, ..r }, 14.0, Strong, Left, p.text);
        if audio.apps.is_empty() {
            c.text(t.no_app_audio, Rect::new(r.x, r.y + 34.0, r.w, 24.0), 14.0, Normal, Left, p.muted);
        }
        for (i, app) in audio.apps.iter().enumerate() {
            let row = Rect::new(r.x, r.y + 34.0 + 38.0 * i as f32, r.w, 24.0);
            let name = if app.key.is_empty() { t.system_sounds } else { &app.name };
            c.text(name, Rect { w: 122.0, ..row }, 14.0, Normal, Left, p.text);
            c.text(&format!("{}%", app.volume), row, 14.0, Normal, Right, p.muted);
            self.slider(Rect::new(row.x + 130.0, row.y, row.w - 182.0, 24.0), app.volume, Slider::App(app.key.clone()));
        }

        if let Some(mic) = &audio.microphone {
            let r = self.card(64.0).pad(14.0, 12.0);
            let label = if mic.muted { t.unmute } else { t.mute };
            let w = c.width(label, 14.0, Strong).ceil() + 32.0;
            let text = Rect::new(r.x, r.y + 1.0, r.w - w - 12.0, 20.0);
            c.text(t.microphone, text, 14.0, Medium, Left, p.text);
            let state = match (mic.muted, mic.users.is_empty()) {
                (true, _) => t.muted.to_string(),
                (false, true) => t.mic_idle.to_string(),
                (false, false) => (t.mic_used)(&mic.users.join(", ")),
            };
            c.text(&state, Rect { y: r.y + 21.0, h: 17.0, ..text }, 12.0, Normal, Left, p.muted);
            self.button(Rect::new(r.right() - w, r.y, w, 40.0), label, mic.muted, Action::MuteMicrophone(!mic.muted));
        }
    }

    // Settings

    fn settings(&mut self) {
        let (c, p) = (self.c, self.p);
        for (title, rows) in settings(self.s.config, self.t, self.s.autostart, self.s.sensor) {
            c.text(title, Rect::new(PAD, self.y, INNER, 20.0), 14.0, Strong, Left, p.text);
            self.y += 26.0;
            let card = self.card(8.0 + 42.0 * rows.len() as f32);
            for (i, (label, control)) in rows.into_iter().enumerate() {
                let r = Rect::new(card.x + 14.0, card.y + 4.0 + 42.0 * i as f32, card.w - 20.0, 42.0);
                c.text(label, Rect { w: 180.0, ..r }, 14.0, Normal, Left, p.text);
                match control {
                    Control::Choice(options) => self.choice(r, options),
                    Control::Toggle(on, setting) => self.toggle(r, on, Action::Set(setting)),
                    Control::Colors => self.colors(r),
                    Control::Button(label, setting) => {
                        let w = c.width(label, 14.0, Strong).ceil() + 24.0;
                        self.button(Rect::new(r.right() - w - 8.0, r.y + 5.0, w, 32.0), label, false, Action::Set(setting));
                    }
                }
            }
        }
    }

    fn choice(&mut self, r: Rect, options: Vec<(&'static str, bool, Setting)>) {
        let (c, p) = (self.c, self.p);
        let mut right = r.right();
        for (label, selected, setting) in options.into_iter().rev() {
            let w = c.width(label, 13.0, Normal).ceil() + 20.0;
            let o = Rect::new(right - w, r.y + 5.0, w, 32.0);
            let action = Action::Set(setting);
            if selected {
                c.fill(o, 6.0, p.accent);
            } else if self.hovered(&action) {
                c.fill(o, 6.0, p.raised);
            }
            c.text(label, o, 13.0, Normal, Center, if selected { p.on_accent } else { p.muted });
            self.ring(o, 6.0, &action);
            self.hits.push(Hit { rect: o, action });
            right -= w + 2.0;
        }
    }

    fn toggle(&mut self, r: Rect, on: bool, action: Action) {
        let (c, p) = (self.c, self.p);
        let o = Rect::new(r.right() - 52.0, r.y + 9.0, 44.0, 24.0);
        if on {
            c.fill(o, 12.0, p.accent);
        } else {
            c.stroke(o.inset(0.5), 12.0, p.muted, 1.0);
        }
        let x = if on { o.right() - 18.0 } else { o.x + 4.0 };
        c.fill(Rect::new(x, o.y + 5.0, 14.0, 14.0), 7.0, if on { p.on_accent } else { p.muted });
        self.ring(o.inset(-3.0), 15.0, &action);
        self.hits.push(Hit { rect: r, action });
    }

    fn colors(&mut self, r: Rect) {
        let (c, p) = (self.c, self.p);
        let mut x = r.right() - 36.0 * ACCENTS.len() as f32 + 4.0;
        for (name, ..) in ACCENTS {
            let o = Rect::new(x, r.y + 5.0, 32.0, 32.0);
            let action = Action::Set(Setting::Accent(name));
            c.fill(o.inset(6.0), 10.0, rgb(accent(name, p.dark), 1.0));
            if name == "system" {
                // Marks the color that follows Windows.
                c.icon(icons::MONITOR, o.x + 10.5, o.y + 10.5, 11.0, p.background_solid(), 2.6);
            }
            if self.s.config.accent == name {
                c.stroke(o.inset(1.0), 15.0, p.text, 2.0);
            } else if self.hovered(&action) {
                c.stroke(o.inset(1.0), 15.0, p.raised, 2.0);
            }
            if self.s.focus.as_ref() == Some(&action) {
                c.stroke(o.inset(-2.0), 18.0, p.text, 1.0);
            }
            self.hits.push(Hit { rect: o, action });
            x += 36.0;
        }
    }

    fn bytes(&self, bytes: u64) -> String {
        self::bytes(self.t, bytes)
    }

    fn rate(&self, bits: f64) -> String {
        if bits >= 1e6 {
            format!("{} Mbps", decimal(self.t, bits / 1e6, 1))
        } else {
            format!("{:.0} kbps", bits / 1e3)
        }
    }
}

enum Control {
    Choice(Vec<(&'static str, bool, Setting)>),
    Toggle(bool, Setting),
    Colors,
    Button(&'static str, Setting),
}

type Group = (&'static str, Vec<(&'static str, Control)>);

fn settings(c: &Config, t: &'static Text, autostart: bool, sensor: bool) -> Vec<Group> {
    use Control::*;
    fn choice<T: PartialEq + Copy>(now: T, options: &[(&'static str, T)], make: fn(T) -> Setting) -> Control {
        Choice(options.iter().map(|(label, v)| (*label, *v == now, make(*v))).collect())
    }
    let module = |on: bool, m: Module| Toggle(on, Setting::Module(m, !on));
    let mut general = vec![
        (
            t.tray_icon,
            choice(
                c.tray_style,
                &[(t.ring, TrayStyle::Ring), (t.number, TrayStyle::Number), (t.battery, TrayStyle::Battery), ("Logo", TrayStyle::Logo)],
                Setting::TrayStyle,
            ),
        ),
        (t.check_every, choice(c.refresh_minutes, &[("1 min", 1), ("5 min", 5), ("15 min", 15)], Setting::RefreshMinutes)),
        // Languages are listed by their own name, so the switch is readable from either one.
        (
            t.language,
            choice(
                c.language,
                &[(t.system, Language::System), ("English", Language::English), ("Español", Language::Spanish)],
                Setting::Language,
            ),
        ),
        (t.show_offline, Toggle(c.show_offline, Setting::ShowOffline(!c.show_offline))),
        (t.autostart, Toggle(autostart, Setting::Autostart(!autostart))),
        (t.updates, Toggle(c.updates, Setting::Updates(!c.updates))),
        (t.cpu_temperature, Toggle(sensor, Setting::CpuTemperature(!sensor))),
    ];
    if c.devices.values().any(|p| p.hidden) {
        general.push((t.hidden_devices, Button(t.show_all, Setting::UnhideAll)));
    }
    vec![
        (
            t.group_summary,
            vec![
                (t.batteries, module(c.summary.batteries, Module::Batteries)),
                (t.performance, module(c.summary.performance, Module::Performance)),
                (t.network, module(c.summary.network, Module::Network)),
                (t.tab_audio, module(c.summary.audio, Module::Audio)),
                (t.brightness, module(c.summary.brightness, Module::Brightness)),
                (t.shortcuts, module(c.summary.shortcuts, Module::Shortcuts)),
            ],
        ),
        (
            t.group_alerts,
            vec![
                (t.low_alert, choice(c.alert_at, &[(t.off, 0), ("10%", 10), ("20%", 20), ("30%", 30)], Setting::AlertAt)),
                (t.high_temperature, choice(c.heat_at, &[(t.off, 0), ("80°", 80), ("85°", 85), ("90°", 90)], Setting::HeatAt)),
            ],
        ),
        (
            t.group_look,
            vec![
                (t.theme, choice(c.theme, &[(t.system, Theme::System), (t.light, Theme::Light), (t.dark, Theme::Dark)], Setting::Theme)),
                (t.accent, Colors),
                (t.layout, choice(c.layout, &[(t.list, Layout::List), (t.tiles, Layout::Tiles)], Setting::Layout)),
                (t.density, choice(c.compact, &[(t.comfortable, false), (t.compact, true)], Setting::Compact)),
                (t.transparency, Toggle(c.transparency, Setting::Transparency(!c.transparency))),
            ],
        ),
        (t.group_general, general),
    ]
}

const GB: f64 = (1u64 << 30) as f64;

fn degrees(v: Option<f32>) -> String {
    v.map(|t| format!("{t:.0}°")).unwrap_or_default()
}

fn percent(v: f32) -> String {
    format!("{v:.0}%")
}

fn decimal(t: &Text, value: f64, digits: usize) -> String {
    format!("{value:.digits$}").replace('.', t.decimal.encode_utf8(&mut [0; 4]))
}

fn bytes(t: &Text, bytes: u64) -> String {
    let gb = bytes as f64 / GB;
    if gb >= 1.0 { format!("{} GB", decimal(t, gb, 1)) } else { format!("{:.0} MB", gb * 1024.0) }
}

/// Rounded on purpose: these are estimates.
pub fn duration(t: &Text, minutes: u32) -> String {
    match minutes {
        0..5 => format!("{} min", minutes.max(1)),
        5..58 => format!("{} min", (minutes + 2) / 5 * 5),
        58..1410 => format!("{} h", (minutes + 30) / 60),
        _ => (t.days)((minutes + 720) / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_round_to_a_readable_unit() {
        let es = Language::Spanish.text();
        let all: Vec<String> = [0, 3, 38, 57, 58, 90, 840, 1409, 1410, 4300].map(|m| duration(es, m)).into();
        assert_eq!(all, ["1 min", "3 min", "40 min", "55 min", "1 h", "2 h", "14 h", "23 h", "1 día", "3 días"]);
    }

    #[test]
    fn numbers_follow_the_language() {
        assert_eq!(bytes(Language::Spanish.text(), 12_025_908_429), "11,2 GB");
        assert_eq!(bytes(Language::English.text(), 12_025_908_429), "11.2 GB");
        assert_eq!(bytes(Language::English.text(), 640 << 20), "640 MB");
    }

    #[test]
    fn slider_maps_the_whole_track() {
        let hit = Hit { rect: Rect::new(10.0, 0.0, 116.0, 24.0), action: Action::Slide(Slider::Volume) };
        assert_eq!([0.0, 18.0, 68.0, 118.0, 500.0].map(|x| hit.slide(x)), [0, 0, 50, 100, 100]);
    }
}
