# Voltray

A lightweight Windows 11 tray app that shows the battery level of your wireless devices.

Click the tray icon to open the panel. Click a device to rename it, change its icon, reorder it, hide it or pin it to the tray. Right-click the tray icon to refresh, open settings or quit.

## Supported devices

| Source | Devices | Tested on hardware |
| --- | --- | --- |
| Windows Bluetooth | Any device whose battery Windows knows, classic or low energy, such as Sony headphones and phones | iPhone |
| Logitech HID++ 2.0 | Mice, keyboards and headsets over a receiver, cable or Bluetooth | PRO X Wireless |
| HyperX dongle | Cloud Flight S | Cloud Flight S |
| Sony HID | DualSense and DualSense Edge over USB or Bluetooth | DualSense, while charging |
| Apple broadcasts | AirPods and Beats: each bud and the case, in 10% steps | No |

AirPods broadcasts are anonymous, so any AirPods very close to the PC are shown. The case only reports while its lid is open or a bud is inside.

A device that stops answering keeps its last level for 15 minutes, then shows as offline.

## Settings

The interface is in English or Spanish and follows the Windows language unless you choose one. Most options are in the panel. They are saved to `%APPDATA%\voltray\config.toml`, where `accent` also takes any `"#rrggbb"` color. Restart the app after editing the file.

## Command line

- `voltray --demo` runs with sample devices and saves nothing.
- `voltray --probe` prints the current readings. Pipe the output, for example `voltray --probe | more`.

## Build

Needs Rust and, for the GNU toolchain, MinGW-w64 on `PATH` (for `windres` and `dlltool`).

```
cargo test
cargo build --release
```

`target\release\voltray.exe` is self-contained: copy it to a permanent folder before turning on "Start with Windows".

## Adding a language

Add a `Text` value and a `Language` variant in `src/i18n.rs`, then list it in `settings` in `src/ui/panel.rs`.

## Adding a device

Add a module under `src/sources` that returns `Reading`s and call it from `poll` in `src/sources/mod.rs`.
