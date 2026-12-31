<div align="center">

<img src="assets/voltray.svg" width="96" alt="">

# Voltray

**The battery of all your wireless devices, and the state of your PC, one click away in the Windows tray.**

[**Download for Windows**](../../releases/latest/download/VoltraySetup.exe) · [All versions](../../releases) · [Español](README.es.md)

</div>

![Voltray: summary, devices, system and audio tabs](docs/images/panel-en.png)

## Install

1. Download [`VoltraySetup.exe`](../../releases/latest/download/VoltraySetup.exe).
2. Open it and follow the steps. It does not ask for administrator rights.
3. Click the Voltray icon next to the clock. If you do not see it, look behind the **^** arrow and drag it to the taskbar.

> [!NOTE]
> The installer is not signed yet, so Windows may show **"Windows protected your PC"**. Choose **More info → Run anyway**.

**Requires** 64-bit Windows 11, or Windows 10 version 1809 or later. Windows 10 is not tested yet.

## Update

Download the [latest version](../../releases/latest) and open it. It replaces the previous one and keeps your settings.

Voltray tells you when there is a new version: a notice appears in the **Summary** tab, with a button that opens the download page. It never downloads or installs anything on its own. To turn it off, go to **Settings → Check for updates**.

Version 0.3.1 does not have this notice, so update it by hand once.

## What it does

| Tab | What you see |
| --- | --- |
| **Summary** | Batteries, processor, graphics, memory, network, volume, monitor brightness and your shortcuts. You choose the sections. |
| **Devices** | Level, connection and estimated time left for each device. |
| **System** | The last minute of activity, the programs that use the most and free disk space. |
| **Audio** | Output device, volume of each app and a microphone mute for the whole system. |

- **Useful tray icon.** The V fills with your lowest battery, and turns green when everything is charging. If a battery is low or the PC is hot, it shows the number. You can also choose a ring, a battery or a number.
- **Shortcuts.** Up to 11 programs, files or folders, one click away. Add them with **+**; right-click one to move or remove it.
- **Brightness.** A slider for each external monitor that allows it, without reaching for its buttons.
- **Alerts that wait.** Low battery and high temperature alerts do not cover full-screen games. You can postpone them or mute them for the day.
- **Yours.** Light and dark themes, six accent colors, two layouts, and your own names, icons and order for devices.
- **Light.** About 3 MB of memory at start, 15 MB with the panel open and 7 MB after closing it.

<img src="docs/images/alerts-en.png" width="460" alt="Low battery and high temperature alerts">

## Supported devices

| Devices | Connection | Tested with |
| --- | --- | --- |
| Logitech mice, keyboards and headsets (HID++ 2.0) | Receiver, cable or Bluetooth | PRO X Wireless |
| HyperX Cloud Flight S | USB receiver | Cloud Flight S |
| PlayStation DualSense and DualSense Edge | Cable or Bluetooth | DualSense, by cable |
| Phones, headphones and others whose battery Windows shows | Bluetooth | iPhone |
| AirPods and Beats, with each earbud and the case | Bluetooth | Not tested yet |

Is yours missing or wrong? [Open an issue](../../issues) with its exact model and how you connect it.

## CPU temperature (optional)

It is off by default, because Windows only gives this reading to system drivers. To turn it on, go to **Settings → CPU temperature**. Windows asks for permission once.

| | |
| --- | --- |
| **What it installs** | [PawnIO](https://pawnio.eu), a signed open-source driver, and a small service that only reads the temperature |
| **Processors** | AMD Ryzen (tested) and Intel Core (not tested yet) |
| **How to remove it** | Turn the option off, or uninstall Voltray |

> [!WARNING]
> Some anti-cheat programs may block this driver. FACEIT is reported to do so. If you play competitively, check their rules before turning it on. Everything else in Voltray works without it.

## Common questions

<details>
<summary><b>My device does not appear</b></summary>

Turn it on, wait a few seconds and press refresh at the top of the panel. For a Bluetooth device, check that Windows itself shows its battery in **Settings → Bluetooth & devices**. AirPods only report while they are in use or their case is open.
</details>

<details>
<summary><b>I cannot change the brightness of my monitor</b></summary>

The monitor needs an option called **DDC/CI**, which is in its own menu and out of reach for Windows. Click the info icon next to the monitor to see the steps. Laptop screens are not supported.
</details>

<details>
<summary><b>It says "Measuring" instead of the time left</b></summary>

Voltray learns from your own use. The estimate appears after the battery level has changed a couple of times.
</details>

<details>
<summary><b>I see AirPods that are not mine</b></summary>

AirPods announce their battery without saying whose they are, so a pair very close to your PC can appear. Click it and choose **Hide**.
</details>

<details>
<summary><b>Does it send my data anywhere?</b></summary>

No. There are no accounts, statistics or ads. Voltray uses the internet for three things: asking GitHub once a day for the latest version number, which you can turn off; a ping to `1.1.1.1` while the network section is on screen; and the PawnIO download if you turn on the CPU temperature.
</details>

<details>
<summary><b>How do I uninstall it?</b></summary>

In **Windows Settings → Apps → Installed apps → Voltray**. This also removes the temperature service, and the driver if Voltray installed it. Your settings stay in `%APPDATA%\voltray`; delete that folder if you do not want them.
</details>

## For developers

Voltray is written in Rust, with no web engine. [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) explains how to build it, add a device or a language, and publish a version. Changes are listed in the [changelog](CHANGELOG.md).

[MIT license](LICENSE). The CPU temperature modules in `assets/pawnio` are from PawnIO, under the LGPL 2.1.

Voltray is an independent project, not affiliated with the brands mentioned here.
