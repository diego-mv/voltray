//! Interface text. Every language fills the same struct, so a missing string does not compile.

use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    English,
    Spanish,
}

impl Language {
    pub fn text(self) -> &'static Text {
        match self {
            Language::System => for_windows(unsafe { GetUserDefaultUILanguage() }),
            Language::English => &ENGLISH,
            Language::Spanish => &SPANISH,
        }
    }
}

/// Picks by primary language, so every regional variant of Spanish matches.
fn for_windows(langid: u16) -> &'static Text {
    const SPANISH_PRIMARY: u16 = 0x0a;
    if langid & 0x3ff == SPANISH_PRIMARY { &SPANISH } else { &ENGLISH }
}

pub struct Text {
    pub devices: &'static str,
    pub settings: &'static str,
    pub searching: &'static str,
    pub searching_detail: &'static str,
    pub none_found: &'static str,
    pub none_found_detail: &'static str,
    pub charging: &'static str,
    pub case: &'static str,
    pub left: &'static str,
    pub right: &'static str,
    pub last_seen_minutes: fn(u64) -> String,
    pub last_seen_hours: fn(u64) -> String,

    pub language: &'static str,
    pub system: &'static str,
    pub theme: &'static str,
    pub light: &'static str,
    pub dark: &'static str,
    pub accent: &'static str,
    pub layout: &'static str,
    pub list: &'static str,
    pub tiles: &'static str,
    pub density: &'static str,
    pub comfortable: &'static str,
    pub compact: &'static str,
    pub transparency: &'static str,
    pub tray_icon: &'static str,
    pub ring: &'static str,
    pub number: &'static str,
    pub battery: &'static str,
    pub low_alert: &'static str,
    pub off: &'static str,
    pub check_every: &'static str,
    pub show_offline: &'static str,
    pub autostart: &'static str,
    pub hidden_devices: &'static str,
    pub show_all: &'static str,

    pub open: &'static str,
    pub refresh: &'static str,
    pub quit: &'static str,
    pub rename: &'static str,
    pub icon: &'static str,
    pub pin: &'static str,
    pub move_up: &'static str,
    pub move_down: &'static str,
    pub hide: &'static str,
    pub mouse: &'static str,
    pub keyboard: &'static str,
    pub headphones: &'static str,
    pub earbuds: &'static str,
    pub gamepad: &'static str,
    pub phone: &'static str,
    pub generic: &'static str,

    pub low_battery: &'static str,
    pub low_battery_detail: fn(&str, u8) -> String,
}

static ENGLISH: Text = Text {
    devices: "Devices",
    settings: "Settings",
    searching: "Looking for devices",
    searching_detail: "This takes a few seconds",
    none_found: "No batteries found",
    none_found_detail: "Turn on a wireless device and refresh",
    charging: "Charging",
    case: "Case",
    left: "L",
    right: "R",
    last_seen_minutes: |n| format!("Last seen {n} min ago"),
    last_seen_hours: |n| format!("Last seen {n} h ago"),
    language: "Language",
    system: "System",
    theme: "Theme",
    light: "Light",
    dark: "Dark",
    accent: "Accent",
    layout: "Layout",
    list: "List",
    tiles: "Tiles",
    density: "Density",
    comfortable: "Comfortable",
    compact: "Compact",
    transparency: "Transparency",
    tray_icon: "Tray icon",
    ring: "Ring",
    number: "Number",
    battery: "Battery",
    low_alert: "Low battery alert",
    off: "Off",
    check_every: "Check every",
    show_offline: "Show offline devices",
    autostart: "Start with Windows",
    hidden_devices: "Hidden devices",
    show_all: "Show all",
    open: "Open",
    refresh: "Refresh",
    quit: "Quit",
    rename: "Rename",
    icon: "Icon",
    pin: "Always show in tray",
    move_up: "Move up",
    move_down: "Move down",
    hide: "Hide",
    mouse: "Mouse",
    keyboard: "Keyboard",
    headphones: "Headphones",
    earbuds: "Earbuds",
    gamepad: "Gamepad",
    phone: "Phone",
    generic: "Generic",
    low_battery: "Low battery",
    low_battery_detail: |name, level| format!("{name} is at {level}%"),
};

static SPANISH: Text = Text {
    devices: "Dispositivos",
    settings: "Configuración",
    searching: "Buscando dispositivos",
    searching_detail: "Tarda unos segundos",
    none_found: "No se encontraron baterías",
    none_found_detail: "Encienda un dispositivo inalámbrico y actualice",
    charging: "Cargando",
    case: "Estuche",
    left: "I",
    right: "D",
    last_seen_minutes: |n| format!("Visto hace {n} min"),
    last_seen_hours: |n| format!("Visto hace {n} h"),
    language: "Idioma",
    system: "Sistema",
    theme: "Tema",
    light: "Claro",
    dark: "Oscuro",
    accent: "Color",
    layout: "Vista",
    list: "Lista",
    tiles: "Mosaicos",
    density: "Densidad",
    comfortable: "Cómoda",
    compact: "Compacta",
    transparency: "Transparencia",
    tray_icon: "Ícono de bandeja",
    ring: "Anillo",
    number: "Número",
    battery: "Batería",
    low_alert: "Alerta de batería baja",
    off: "No",
    check_every: "Actualizar cada",
    show_offline: "Mostrar desconectados",
    autostart: "Iniciar con Windows",
    hidden_devices: "Dispositivos ocultos",
    show_all: "Mostrar todos",
    open: "Abrir",
    refresh: "Actualizar",
    quit: "Salir",
    rename: "Cambiar nombre",
    icon: "Ícono",
    pin: "Mostrar siempre en la bandeja",
    move_up: "Subir",
    move_down: "Bajar",
    hide: "Ocultar",
    mouse: "Mouse",
    keyboard: "Teclado",
    headphones: "Auriculares",
    earbuds: "Auriculares in-ear",
    gamepad: "Control",
    phone: "Teléfono",
    generic: "Genérico",
    low_battery: "Batería baja",
    low_battery_detail: |name, level| format!("{name} tiene {level}% de batería"),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_language_selects_spanish_for_any_region_and_english_otherwise() {
        for spanish in [0x0c0a, 0x340a, 0x080a, 0x2c0a] {
            assert_eq!(for_windows(spanish).settings, "Configuración");
        }
        for other in [0x0409, 0x0416, 0x0407] {
            assert_eq!(for_windows(other).settings, "Settings");
        }
    }

    #[test]
    fn explicit_choice_overrides_windows() {
        assert_eq!(Language::Spanish.text().devices, "Dispositivos");
        assert_eq!(Language::English.text().devices, "Devices");
        assert_eq!((Language::Spanish.text().low_battery_detail)("Mouse", 9), "Mouse tiene 9% de batería");
    }
}
