//! Draws the flyout and records what can be clicked. Holds no window state.

use super::canvas::{Align, Canvas, Color, Font, Rect, rgb};
use crate::config::{Config, Layout, Theme, TrayStyle};
use crate::domain::{Device, Kind, Reading};
use crate::i18n::{Language, Text};
use std::time::Instant;

pub const WIDTH: f32 = 348.0;
const PAD: f32 = 12.0;
const HEADER: f32 = 52.0;
const SETTING: f32 = 44.0;
const TILE: f32 = 128.0;

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Devices,
    Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Refresh,
    OpenSettings,
    Back,
    Device(String),
    Set(Setting),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Language(Language),
    Theme(Theme),
    Accent(&'static str),
    Layout(Layout),
    Compact(bool),
    Transparency(bool),
    TrayStyle(TrayStyle),
    AlertAt(u8),
    RefreshMinutes(u32),
    ShowOffline(bool),
    Autostart(bool),
    UnhideAll,
}

pub struct Hit {
    pub rect: Rect,
    pub action: Action,
}

pub struct Palette {
    pub background: Color,
    text: Color,
    dim: Color,
    faint: Color,
    hover: Color,
    accent: Color,
    on_accent: Color,
    low: Color,
    charging: Color,
}

pub const LOW: u32 = 0xe5484d;
pub const CHARGING: u32 = 0x30a46c;

impl Palette {
    pub fn new(dark: bool, accent: u32, transparent: bool) -> Palette {
        let ink = if dark { 0xffffff } else { 0x000000 };
        let alpha = match (transparent, dark) {
            (false, _) => 1.0,
            (true, true) => 0.6,
            (true, false) => 0.8,
        };
        let luma = (accent >> 16 & 0xff) * 3 + (accent >> 8 & 0xff) * 6 + (accent & 0xff);
        Palette {
            background: rgb(if dark { 0x202024 } else { 0xf5f5f7 }, alpha),
            text: rgb(ink, if dark { 1.0 } else { 0.9 }),
            dim: rgb(ink, 0.62),
            faint: rgb(ink, 0.12),
            hover: rgb(ink, 0.06),
            accent: rgb(accent, 1.0),
            on_accent: rgb(if luma > 1500 { 0x000000 } else { 0xffffff }, 1.0),
            low: rgb(LOW, 1.0),
            charging: rgb(CHARGING, 1.0),
        }
    }
}

pub struct Scene<'a> {
    pub view: View,
    pub config: &'a Config,
    pub devices: &'a [Device],
    pub palette: Palette,
    pub hover: Option<Action>,
    pub focus: Option<Action>,
    /// Device being renamed and its text so far.
    pub rename: Option<(&'a str, &'a str)>,
    pub polling: bool,
    pub autostart: bool,
    /// Opening animation progress, 0 to 1.
    pub reveal: f32,
    pub scroll: f32,
    pub height: f32,
}

pub fn content_height(view: View, config: &Config, devices: usize) -> f32 {
    let body = match view {
        View::Settings => SETTING * settings(config, false).len() as f32,
        View::Devices if devices == 0 => 120.0,
        View::Devices => match config.layout {
            Layout::List => row_height(config) * devices as f32,
            Layout::Tiles => tile_height(config) * devices.div_ceil(3) as f32,
        },
    };
    HEADER + body + PAD
}

fn row_height(c: &Config) -> f32 {
    if c.compact { 48.0 } else { 64.0 }
}

fn tile_height(c: &Config) -> f32 {
    if c.compact { TILE - 16.0 } else { TILE }
}

impl Scene<'_> {
    pub fn draw(&self, c: &Canvas) -> Vec<Hit> {
        let mut hits = Vec::new();
        c.begin(self.palette.background);
        self.header(c, &mut hits);
        let body = Rect::new(0.0, HEADER, WIDTH, self.height - HEADER);
        c.clip(body);
        let from = hits.len();
        match self.view {
            View::Settings => self.settings(c, &mut hits),
            View::Devices if self.devices.is_empty() => self.empty(c),
            View::Devices => match self.config.layout {
                Layout::List => self.list(c, &mut hits),
                Layout::Tiles => self.tiles(c, &mut hits),
            },
        }
        c.unclip();
        // Rows scrolled under the header must not be clickable through it.
        for h in &mut hits[from..] {
            let bottom = h.rect.y + h.rect.h;
            h.rect.y = h.rect.y.max(HEADER);
            h.rect.h = (bottom - h.rect.y).max(0.0);
        }
        hits
    }

    fn header(&self, c: &Canvas, hits: &mut Vec<Hit>) {
        let p = &self.palette;
        let t = self.config.language.text();
        let mut x = PAD + 8.0;
        if self.view == View::Settings {
            self.icon_button(c, hits, Rect::new(PAD - 2.0, 10.0, 32.0, 32.0), "\u{e72b}", Action::Back);
            x = PAD + 38.0;
        }
        let title = if self.view == View::Settings { t.settings } else { t.devices };
        c.text(title, Rect::new(x, 10.0, 160.0, 32.0), 16.0, Font::Strong, Align::Left, p.text);
        if self.view == View::Devices {
            let right = WIDTH - PAD - 32.0;
            self.icon_button(c, hits, Rect::new(right - 36.0, 10.0, 32.0, 32.0), "\u{e72c}", Action::Refresh);
            self.icon_button(c, hits, Rect::new(right, 10.0, 32.0, 32.0), "\u{e713}", Action::OpenSettings);
        }
    }

    fn icon_button(&self, c: &Canvas, hits: &mut Vec<Hit>, r: Rect, glyph: &str, action: Action) {
        let busy = self.polling && action == Action::Refresh;
        self.highlight(c, r, &action);
        c.text(glyph, r, 15.0, Font::Icon, Align::Center, if busy { self.palette.accent } else { self.palette.dim });
        hits.push(Hit { rect: r, action });
    }

    fn highlight(&self, c: &Canvas, r: Rect, action: &Action) {
        if self.hover.as_ref() == Some(action) {
            c.fill(r, 6.0, self.palette.hover);
        }
        if self.focus.as_ref() == Some(action) {
            c.stroke(r.inset(1.0), 6.0, self.palette.text, 1.5);
        }
    }

    fn empty(&self, c: &Canvas) {
        let p = &self.palette;
        let t = self.config.language.text();
        let (title, detail) = if self.polling {
            (t.searching, t.searching_detail)
        } else {
            (t.none_found, t.none_found_detail)
        };
        c.text(title, Rect::new(PAD, HEADER + 26.0, WIDTH - 2.0 * PAD, 24.0), 14.0, Font::Strong, Align::Center, p.text);
        c.text(detail, Rect::new(PAD, HEADER + 50.0, WIDTH - 2.0 * PAD, 20.0), 12.0, Font::Text, Align::Center, p.dim);
    }

    fn level_color(&self, d: &Device) -> Color {
        let r = &d.reading;
        if !d.online {
            self.palette.dim
        } else if r.charging {
            self.palette.charging
        } else if r.level <= self.config.alert_at.max(10) {
            self.palette.low
        } else {
            self.palette.accent
        }
    }

    fn dial(&self, c: &Canvas, d: &Device, (cx, cy): (f32, f32), radius: f32, width: f32) {
        let p = &self.palette;
        c.arc(cx, cy, radius, 1.0, p.faint, width);
        c.arc(cx, cy, radius, d.reading.level as f32 / 100.0 * self.reveal, self.level_color(d), width);
        let r = Rect::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
        c.text(kind_glyph(d.reading.kind), r, radius * 0.8, Font::Icon, Align::Center, if d.online { p.text } else { p.dim });
    }

    fn list(&self, c: &Canvas, hits: &mut Vec<Hit>) {
        let p = &self.palette;
        let h = row_height(self.config);
        for (i, d) in self.devices.iter().enumerate() {
            let r = Rect::new(PAD - 4.0, HEADER + h * i as f32 - self.scroll, WIDTH - 2.0 * PAD + 8.0, h - 2.0);
            let action = Action::Device(d.reading.id.clone());
            self.highlight(c, r, &action);

            let radius = if self.config.compact { 15.0 } else { 20.0 };
            let cy = r.y + r.h / 2.0;
            self.dial(c, d, (r.x + 12.0 + radius, cy), radius, 3.0);

            let x = r.x + 24.0 + radius * 2.0;
            let right = 62.0;
            let w = r.x + r.w - right - x - 8.0;
            let detail = detail(d, self.config.language.text());
            let name_y = if detail.is_empty() { cy - 10.0 } else { cy - 19.0 };
            self.name(c, &d.reading, Rect::new(x, name_y, w, 20.0), 14.0, Align::Left);
            c.text(&detail, Rect::new(x, cy + 1.0, w, 17.0), 12.0, Font::Text, Align::Left, p.dim);

            let level = format!("{}%", d.reading.level);
            let color = if d.online { p.text } else { p.dim };
            c.text(&level, Rect::new(r.x + r.w - right - 10.0, r.y, right, r.h), 18.0, Font::Strong, Align::Right, color);
            hits.push(Hit { rect: r, action });
        }
    }

    fn tiles(&self, c: &Canvas, hits: &mut Vec<Hit>) {
        let p = &self.palette;
        let w = (WIDTH - 2.0 * PAD + 8.0) / 3.0;
        let h = tile_height(self.config);
        for (i, d) in self.devices.iter().enumerate() {
            let (col, row) = ((i % 3) as f32, (i / 3) as f32);
            let r = Rect::new(PAD - 4.0 + w * col, HEADER + h * row - self.scroll, w - 2.0, h - 2.0);
            let action = Action::Device(d.reading.id.clone());
            self.highlight(c, r, &action);
            let radius = if self.config.compact { 24.0 } else { 30.0 };
            self.dial(c, d, (r.x + r.w / 2.0, r.y + 12.0 + radius), radius, 4.0);
            let y = r.y + 18.0 + radius * 2.0;
            let color = if d.online { p.text } else { p.dim };
            let bolt = if d.reading.charging && d.online { " ⚡\u{fe0e}" } else { "" };
            c.text(&format!("{}%{bolt}", d.reading.level), Rect::new(r.x, y, r.w, 20.0), 15.0, Font::Strong, Align::Center, color);
            self.name(c, &d.reading, Rect::new(r.x + 6.0, y + 20.0, r.w - 12.0, 16.0), 12.0, Align::Center);
            hits.push(Hit { rect: r, action });
        }
    }

    fn name(&self, c: &Canvas, reading: &Reading, r: Rect, size: f32, align: Align) {
        let p = &self.palette;
        match self.rename.filter(|(id, _)| *id == reading.id) {
            Some((_, text)) => {
                c.fill(Rect::new(r.x - 4.0, r.y - 1.0, r.w + 8.0, r.h + 2.0), 4.0, p.faint);
                c.fill(Rect::new(r.x - 4.0, r.y + r.h, r.w + 8.0, 1.5), 0.0, p.accent);
                // Keep the end of long names, where the typing happens, in view.
                let mut start = 0;
                while c.text_width(&text[start..], size, Font::Text) > r.w - 4.0 {
                    start += text[start..].chars().next().map_or(1, char::len_utf8);
                }
                let shown = &text[start..];
                c.text(shown, r, size, Font::Text, Align::Left, p.text);
                let caret = r.x + c.text_width(shown, size, Font::Text) + 1.0;
                c.fill(Rect::new(caret, r.y + 2.0, 1.0, r.h - 4.0), 0.0, p.text);
            }
            None => c.text(&reading.name, r, size, Font::Text, align, p.text),
        }
    }

    fn settings(&self, c: &Canvas, hits: &mut Vec<Hit>) {
        let p = &self.palette;
        for (i, (label, control)) in settings(self.config, self.autostart).into_iter().enumerate() {
            let y = HEADER + SETTING * i as f32 - self.scroll;
            c.text(label, Rect::new(PAD + 8.0, y, 150.0, SETTING), 13.0, Font::Text, Align::Left, p.text);
            let right = WIDTH - PAD - 8.0;
            match control {
                Control::Choice(options) => {
                    let widths: Vec<f32> =
                        options.iter().map(|(t, ..)| c.text_width(t, 12.0, Font::Text).ceil() + 18.0).collect();
                    let total: f32 = widths.iter().sum();
                    let mut x = right - total;
                    c.fill(Rect::new(x - 2.0, y + 7.0, total + 4.0, 30.0), 7.0, p.hover);
                    for ((text, selected, setting), w) in options.into_iter().zip(widths) {
                        let r = Rect::new(x, y + 9.0, w, 26.0);
                        let action = Action::Set(setting);
                        if selected {
                            c.fill(r, 5.0, p.accent);
                        }
                        self.highlight(c, r, &action);
                        c.text(text, r, 12.0, Font::Text, Align::Center, if selected { p.on_accent } else { p.dim });
                        hits.push(Hit { rect: r, action });
                        x += w;
                    }
                }
                Control::Toggle(on, setting) => {
                    let r = Rect::new(right - 40.0, y + 12.0, 40.0, 20.0);
                    let action = Action::Set(setting);
                    if on {
                        c.fill(r, 10.0, p.accent);
                    } else {
                        c.stroke(r.inset(0.5), 10.0, p.dim, 1.0);
                    }
                    let knob = Rect::new(if on { r.x + 24.0 } else { r.x + 4.0 }, r.y + 4.0, 12.0, 12.0);
                    c.fill(knob, 6.0, if on { p.on_accent } else { p.dim });
                    if self.focus.as_ref() == Some(&action) {
                        c.stroke(Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), 13.0, p.text, 1.5);
                    }
                    hits.push(Hit { rect: Rect::new(PAD, y, WIDTH - 2.0 * PAD, SETTING), action });
                }
                Control::Swatches => {
                    let mut x = right - 26.0 * ACCENTS.len() as f32;
                    for name in ACCENTS {
                        let r = Rect::new(x, y + 9.0, 26.0, 26.0);
                        let action = Action::Set(Setting::Accent(name));
                        let hex = u32::from_str_radix(name.trim_start_matches('#'), 16).ok();
                        c.fill(r.inset(4.0), 9.0, rgb(hex.unwrap_or_else(crate::system::accent), 1.0));
                        if hex.is_none() {
                            // A monitor marks the swatch that follows the system color.
                            c.text("\u{e770}", r, 9.0, Font::Icon, Align::Center, rgb(0xffffff, 1.0));
                        }
                        if self.config.accent == name {
                            c.stroke(r.inset(1.5), 11.5, p.text, 1.5);
                        }
                        self.highlight(c, r, &action);
                        hits.push(Hit { rect: r, action });
                        x += 26.0;
                    }
                }
                Control::Button(text, setting) => {
                    let w = c.text_width(text, 12.0, Font::Text).ceil() + 24.0;
                    let r = Rect::new(right - w, y + 8.0, w, 28.0);
                    let action = Action::Set(setting);
                    c.fill(r, 6.0, p.hover);
                    self.highlight(c, r, &action);
                    c.text(text, r, 12.0, Font::Text, Align::Center, p.text);
                    hits.push(Hit { rect: r, action });
                }
            }
        }
    }
}

const ACCENTS: [&str; 6] = ["system", "#7c5cff", "#0091ff", "#12a594", "#f76b15", "#e93d82"];

enum Control {
    Choice(Vec<(&'static str, bool, Setting)>),
    Toggle(bool, Setting),
    Swatches,
    Button(&'static str, Setting),
}

fn settings(c: &Config, autostart: bool) -> Vec<(&'static str, Control)> {
    use Control::*;
    fn choice<T: PartialEq + Copy>(now: T, options: &[(&'static str, T)], make: fn(T) -> Setting) -> Control {
        Choice(options.iter().map(|(t, v)| (*t, *v == now, make(*v))).collect())
    }
    let t = c.language.text();
    let mut out = vec![
        // Languages are listed by their own name, so the switch is readable from either one.
        (
            t.language,
            choice(
                c.language,
                &[(t.system, Language::System), ("English", Language::English), ("Español", Language::Spanish)],
                Setting::Language,
            ),
        ),
        (t.theme, choice(c.theme, &[(t.system, Theme::System), (t.light, Theme::Light), (t.dark, Theme::Dark)], Setting::Theme)),
        (t.accent, Swatches),
        (t.layout, choice(c.layout, &[(t.list, Layout::List), (t.tiles, Layout::Tiles)], Setting::Layout)),
        (t.density, choice(c.compact, &[(t.comfortable, false), (t.compact, true)], Setting::Compact)),
        (t.transparency, Toggle(c.transparency, Setting::Transparency(!c.transparency))),
        (
            t.tray_icon,
            choice(
                c.tray_style,
                &[(t.ring, TrayStyle::Ring), (t.number, TrayStyle::Number), (t.battery, TrayStyle::Battery)],
                Setting::TrayStyle,
            ),
        ),
        (t.low_alert, choice(c.alert_at, &[(t.off, 0), ("10%", 10), ("20%", 20), ("30%", 30)], Setting::AlertAt)),
        (t.check_every, choice(c.refresh_minutes, &[("1 min", 1), ("5 min", 5), ("15 min", 15)], Setting::RefreshMinutes)),
        (t.show_offline, Toggle(c.show_offline, Setting::ShowOffline(!c.show_offline))),
        (t.autostart, Toggle(autostart, Setting::Autostart(!autostart))),
    ];
    if c.devices.values().any(|p| p.hidden) {
        out.push((t.hidden_devices, Button(t.show_all, Setting::UnhideAll)));
    }
    out
}

fn detail(d: &Device, t: &Text) -> String {
    if !d.online {
        let minutes = Instant::now().duration_since(d.seen).as_secs() / 60;
        return if minutes < 60 { (t.last_seen_minutes)(minutes) } else { (t.last_seen_hours)(minutes / 60) };
    }
    if !d.reading.parts.is_empty() {
        let label = |l| match l {
            "L" => t.left,
            "R" => t.right,
            _ => t.case,
        };
        let part = |p: &crate::domain::Part| format!("{} {}%{}", label(p.label), p.level, if p.charging { "+" } else { "" });
        return d.reading.parts.iter().map(part).collect::<Vec<_>>().join("   ");
    }
    if d.reading.charging { t.charging.into() } else { String::new() }
}

fn kind_glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::Mouse => "\u{e962}",
        Kind::Keyboard => "\u{e92e}",
        Kind::Headphones => "\u{e7f6}",
        Kind::Earbuds => "\u{f4c0}",
        Kind::Gamepad => "\u{e7fc}",
        Kind::Phone => "\u{e8ea}",
        Kind::Other => "\u{e702}",
    }
}
