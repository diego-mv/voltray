<img src="assets/voltray.svg" width="72" alt="">

# Voltray

A lightweight Windows 11 tray app that shows the battery level of your wireless devices, along with system load, network and audio controls.

Click the tray icon to open the panel. Click a device to rename it, change its icon, reorder it, hide it or pin it to the tray. Right-click the tray icon to refresh, open settings or quit.

The tray icon shows the most urgent fact: a high temperature, then a low battery, then a bolt while something charges, then the device you chose, or just the logo.

## Install

Run `VoltraySetup.exe`. It installs for the current user, without administrator rights, in English or Spanish. It needs 64-bit Windows 10 (1809) or later; the look is made for Windows 11. The installer is not signed, so Windows may show a warning the first time.

Uninstall it from Windows settings. That also removes the CPU temperature service and its driver, and keeps your settings in `%APPDATA%\voltray`.

## Panel

- **Summary**: batteries, processor, graphics, memory, network and volume. Choose the sections in settings.
- **Devices**: connection and time left for each device. The estimate appears after the level has dropped (or risen) two steps.
- **System**: the last minute of load, the busiest programs and free disk space.
- **Audio**: output device, volume of each app and a system-wide microphone mute.

Alerts for low battery and high temperature can be postponed or muted until midnight. They wait while a full-screen program is running.


### Processor temperature

Windows does not give it to normal programs, so it is off until you turn on "CPU temperature" in settings. Voltray then downloads [PawnIO](https://pawnio.eu) 2.2.0, a signed open-source driver, checks its hash and asks for permission once. A small service, `VoltraySensor`, reads the temperature; the panel stays without privileges. Turning the option off removes the service, and the driver if Voltray installed it.

It is made for AMD Ryzen and Intel Core processors, but only tested on a Ryzen 5 5600X. Some anti-cheat programs, such as FACEIT, may block the driver.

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

The interface is in English or Spanish and follows the Windows language unless you choose one. Most options are in the panel. They are saved to `%APPDATA%\voltray\config.toml`, where `accent` also takes any `"#rrggbb"` color. Restart the app after editing the file. Known devices and what was learned about their batteries are in `devices.toml`, in the same folder.

## Command line

- `voltray --demo` runs with sample devices and saves nothing.
- `voltray --render <folder>` (debug builds) draws every screen to image files without opening a window.
- `voltray --probe` prints the current readings. Pipe the output, for example `voltray --probe | more`.

## Build

Needs Rust and, for the GNU toolchain, MinGW-w64 on `PATH` (for `windres` and `dlltool`).

```
cargo test
cargo build --release
```

`target\release\voltray.exe` is self-contained. To package it, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run `iscc installer\voltray.iss`, which writes `target\installer\VoltraySetup.exe`. For a new version, change the number in `Cargo.toml` and `assets/voltray.rc`.

## Adding a language

Add a `Text` value and a `Language` variant in `src/i18n.rs`, then list it in `settings` in `src/ui/panel.rs`.

## Adding a device

Add a module under `src/sources` that returns `Reading`s and call it from `poll` in `src/sources/mod.rs`.
