# Development

## Build

You need Windows, Rust and, for the GNU toolchain used in releases, MinGW-w64 on `PATH` (it provides `gcc`, `windres` and `dlltool`).

```
cargo test
cargo build --release
```

`target\release\voltray.exe` is self-contained. To package it, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run `iscc installer\voltray.iss`, which writes `target\installer\VoltraySetup.exe`.

## Try it without touching your settings

| Command | What it does |
| --- | --- |
| `voltray --demo` | Runs with sample devices and saves nothing |
| `voltray --probe \| more` | Prints the current readings |
| `voltray --render <folder> [es]` | Draws every screen to image files without opening a window (debug builds) |

## Publish a version

1. Set the same number in `Cargo.toml` and `assets/voltray.rc` (four places, two of them with commas).
2. Add a `## <version>` section at the top of `CHANGELOG.md`. It becomes the release notes.
3. Commit, then push a tag:

   ```
   git tag v<version>
   git push origin main v<version>
   ```

GitHub Actions then tests, builds and publishes the installer with its SHA-256. It stops if the tag, the program and the changelog do not agree. The download links in the README always point to the latest release, and installed copies show a notice within a day.

## Where things are

| Path | Contents |
| --- | --- |
| `src/sources` | One module per kind of device |
| `src/domain.rs`, `src/estimate.rs` | Known devices, alerts and time left |
| `src/monitor` | Load, network, disks, programs and audio |
| `src/sensor` | CPU temperature: driver access, service and its installation |
| `src/sign.rs` | Rules of the tray icon: what it says and when |
| `assets/tray` | Tray icons for dark and light taskbars; `tray.rc` gives them their numbers |
| `src/screens.rs` | Monitor brightness over DDC/CI |
| `src/shortcuts.rs` | Shortcuts; the Windows shell runs in short-lived processes |
| `src/update.rs` | Check for a newer release |
| `src/ui` | Windows and drawing (Direct2D); `panel.rs` has every tab |
| `installer` | Inno Setup script |

**Add a device:** create a module in `src/sources` that returns `Reading`s and call it from `poll` in `src/sources/mod.rs`.

**Add a language:** add a `Text` value and a `Language` variant in `src/i18n.rs`, then list it in `settings` in `src/ui/panel.rs`.

## Settings files

They are in `%APPDATA%\voltray`. Close Voltray before editing them.

- `config.toml` has the options. `accent` also takes any `"#rrggbb"` color.
- `devices.toml` has the known devices and what was learned about their batteries.

## CPU temperature

Only kernel code can read it. The option downloads a pinned PawnIO release, checks its SHA-256 and installs it, then copies Voltray to `Program Files\Voltray`, where only administrators can write, and registers it as the `VoltraySensor` service. The service answers each connection to a read-only pipe with one number, so the panel never runs with privileges.

`assets/pawnio` contains two unmodified PawnIO modules under the LGPL 2.1. See the [README there](../assets/pawnio/README.md).
