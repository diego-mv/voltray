//! User preferences, stored as TOML in %APPDATA%\voltray\config.toml.

use crate::domain::{Device, Kind, Store};
use crate::i18n::Language;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    #[default]
    List,
    Tiles,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrayStyle {
    #[default]
    Ring,
    Number,
    Battery,
    Logo,
}

/// Sections of the summary tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub batteries: bool,
    pub performance: bool,
    pub network: bool,
    pub audio: bool,
}

impl Default for Summary {
    fn default() -> Self {
        Summary { batteries: true, performance: true, network: true, audio: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub theme: Theme,
    /// "system", a preset from `ui::theme` or a "#rrggbb" color.
    pub accent: String,
    pub layout: Layout,
    pub compact: bool,
    pub transparency: bool,
    pub tray_style: TrayStyle,
    /// Device shown in the tray; the lowest battery when unset.
    pub tray_device: Option<String>,
    /// Low battery threshold in percent; 0 turns alerts off.
    pub alert_at: u8,
    /// Graphics card limit in Celsius; 0 turns alerts off.
    pub heat_at: u8,
    pub refresh_minutes: u32,
    pub show_offline: bool,
    /// Ask GitHub once a day for a newer version.
    pub updates: bool,
    pub summary: Summary,
    /// Device ids in display order. Unlisted devices follow.
    pub order: Vec<String>,
    pub devices: BTreeMap<String, DevicePrefs>,
    /// Demo mode: changes last until exit.
    #[serde(skip)]
    pub ephemeral: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicePrefs {
    pub name: Option<String>,
    pub icon: Option<Kind>,
    pub hidden: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            language: Language::System,
            theme: Theme::System,
            accent: "system".into(),
            layout: Layout::Tiles,
            compact: false,
            transparency: true,
            tray_style: TrayStyle::Ring,
            tray_device: None,
            alert_at: 20,
            heat_at: 85,
            refresh_minutes: 5,
            show_offline: true,
            updates: true,
            summary: Summary::default(),
            order: vec![],
            devices: BTreeMap::new(),
            ephemeral: false,
        }
    }
}

fn path(file: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("voltray").join(file))
}

fn read<T: Default + for<'a> Deserialize<'a>>(file: &str) -> T {
    let Some(path) = path(file) else { return T::default() };
    let Ok(text) = std::fs::read_to_string(&path) else { return T::default() };
    toml::from_str(&text).unwrap_or_else(|_| {
        // Keep a hand-edited file with a typo instead of overwriting it on the next save.
        let _ = std::fs::copy(&path, path.with_extension("invalid.toml"));
        T::default()
    })
}

fn write<T: Serialize>(file: &str, value: &T) {
    let (Some(path), Ok(text)) = (path(file), toml::to_string_pretty(value)) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Replace atomically so a crash cannot leave a truncated file.
    let temp = path.with_extension("tmp");
    if std::fs::write(&temp, text).is_ok() {
        let _ = std::fs::rename(&temp, &path);
    }
}

impl Config {
    pub fn load() -> Config {
        read("config.toml")
    }

    pub fn save(&self) {
        if !self.ephemeral {
            write("config.toml", self);
        }
    }

    /// Known devices, their last level and what was learned about their batteries.
    pub fn load_devices(&self) -> Store {
        if self.ephemeral { Store::default() } else { read("devices.toml") }
    }

    pub fn save_devices(&self, store: &Store) {
        if !self.ephemeral {
            write("devices.toml", store);
        }
    }

    pub fn prefs(&mut self, id: &str) -> &mut DevicePrefs {
        self.devices.entry(id.to_string()).or_default()
    }


    fn hidden(&self, id: &str) -> bool {
        self.devices.get(id).is_some_and(|p| p.hidden)
    }

    /// Devices to display, in user order, with custom names and icons applied.
    pub fn arrange(&self, devices: &[Device]) -> Vec<Device> {
        let mut out: Vec<Device> = devices
            .iter()
            .filter(|d| !self.hidden(&d.reading.id) && (d.online || self.show_offline))
            .cloned()
            .collect();
        out.sort_by_key(|d| self.order.iter().position(|id| *id == d.reading.id).unwrap_or(usize::MAX));
        for d in &mut out {
            if let Some(p) = self.devices.get(&d.reading.id) {
                if let Some(name) = &p.name {
                    d.reading.name = name.clone();
                }
                d.reading.kind = p.icon.unwrap_or(d.reading.kind);
            }
        }
        out
    }

    /// Moves a device within the visible list by `delta` positions.
    pub fn move_device(&mut self, visible: &[Device], id: &str, delta: isize) {
        let mut ids: Vec<String> = visible.iter().map(|d| d.reading.id.clone()).collect();
        let Some(from) = ids.iter().position(|i| i == id) else { return };
        let Some(to) = from.checked_add_signed(delta).filter(|t| *t < ids.len()) else { return };
        ids.swap(from, to);
        // Keep the place of devices that are not visible right now.
        ids.extend(self.order.iter().filter(|o| !visible.iter().any(|d| d.reading.id == **o)).cloned());
        self.order = ids;
    }

    /// Device represented by the tray icon.
    pub fn tray_pick<'a>(&self, visible: &'a [Device]) -> Option<&'a Device> {
        let pinned = self.tray_device.as_ref().and_then(|id| visible.iter().find(|d| d.reading.id == *id && d.online));
        pinned.or_else(|| visible.iter().filter(|d| d.online).min_by_key(|d| d.reading.level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Reading;
    use crate::domain::Link;

    fn device(id: &str, level: u8) -> Device {
        let reading = Reading { id: id.into(), name: id.into(), kind: Kind::Other, level, charging: false, parts: vec![], link: Link::Cable };
        Device { reading, seen: 0, online: true, track: Default::default() }
    }

    fn ids(devices: &[Device]) -> Vec<&str> {
        devices.iter().map(|d| d.reading.id.as_str()).collect()
    }

    #[test]
    fn round_trips_and_fills_missing_fields() {
        let mut c = Config { layout: Layout::Tiles, tray_device: Some("a".into()), ..Config::default() };
        c.prefs("bt:1").icon = Some(Kind::Earbuds);
        assert_eq!(toml::from_str::<Config>(&toml::to_string_pretty(&c).unwrap()).unwrap(), c);
        let partial: Config = toml::from_str("compact = true").unwrap();
        assert!(partial.compact && partial.alert_at == 20 && partial.updates);
    }

    #[test]
    fn arrange_applies_order_names_and_hidden() {
        let mut c = Config { order: vec!["c".into(), "a".into()], ..Config::default() };
        c.prefs("b").hidden = true;
        c.prefs("a").name = Some("Desk mouse".into());
        let out = c.arrange(&[device("a", 1), device("b", 2), device("c", 3), device("d", 4)]);
        assert_eq!(ids(&out), ["c", "a", "d"]);
        assert_eq!(out[1].reading.name, "Desk mouse");
    }

    #[test]
    fn moving_keeps_absent_devices_and_ignores_edges() {
        let mut c = Config { order: vec!["away".into(), "a".into(), "b".into()], ..Config::default() };
        let visible = [device("a", 1), device("b", 2)];
        c.move_device(&visible, "a", -1);
        assert_eq!(c.order, ["away", "a", "b"]);
        c.move_device(&visible, "a", 1);
        assert_eq!(c.order, ["b", "a", "away"]);
    }

    #[test]
    fn tray_shows_the_pinned_device_or_the_lowest() {
        let mut c = Config::default();
        let mut visible = vec![device("a", 80), device("b", 20)];
        assert_eq!(c.tray_pick(&visible).unwrap().reading.id, "b");
        c.tray_device = Some("a".into());
        assert_eq!(c.tray_pick(&visible).unwrap().reading.id, "a");
        visible[0].online = false;
        assert_eq!(c.tray_pick(&visible).unwrap().reading.id, "b");
    }
}
