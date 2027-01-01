<div align="center">

<img src="docs/icon.png" width="96" alt="mchose icon">

# mchose-rs

One program for MCHOSE mice. DPI, polling rate, buttons, lighting and MagDock, without the Electron driver.

Unofficial. Not made by, affiliated with, or endorsed by MCHOSE.

[Download 2.0.0](https://github.com/H4nn3sUL/mchose-rs/releases/tag/v2.0.0)

<img src="docs/window.png" width="360" alt="mchose window">

</div>

## What you get

One executable. Double-click it and the window opens. Closing the window leaves it in the tray. From a terminal, the same file takes a command, prints the result, and exits. There is no second executable, no service, no telemetry, and no Zadig driver.

Windows, Linux and macOS are three separate downloads. The browser page works in Chrome or Edge with no install.

Settings, the one-time config backup, presets and the frame log live in the app data folder: `%APPDATA%\mchose-rs` on Windows, `~/.config/mchose-rs` elsewhere.

## Window

The window is a sidebar and a content column, drawn in software. There is no OpenGL context and no embedded CJK font file, which is what used to hold the process around 150 MB. Idle use is a small native window: on the order of 10–20 MB, not 1.5 MB. A Win32 window cannot sit at a megabyte once user32 and a glyph cache are mapped. It redraws only when something changed.

Pages: Overview, DPI, Buttons (L7), Lighting (when a MagDock or the mouse's own light is present), Sensor, Profiles (L7) and Settings. Settings works with no mouse plugged in.

Settings cover start at login, start hidden, close to tray or quit, system / light / dark, language, poll interval, a low-battery tray notice, applying a preset when a mouse connects, and the config folder. The window remembers its size. A second launch shows the window that is already running instead of opening another HID session.

Light and Dark follow the system unless you pick one. The choice is saved in `ui.conf` (`theme=system|light|dark`, and the old `light=0|1` key still loads). The first launch follows the system.

The window language follows the system the first time, then stays where you set it. English, Deutsch, 中文, Français and Español. On Windows, CJK is drawn with Microsoft YaHei, one glyph at a time. Commands in the terminal stay English.

Closing the window hides it in the tray. The tray can show the window, switch an L7 profile or DPI stage, and quit. `--no-tray` makes close quit. `--start-hidden` is what "start at login" registers: a Run key on Windows, `~/.config/autostart/mchose.desktop` on Linux, and `~/Library/LaunchAgents/rs.mchose.plist` on macOS (loaded with `launchctl bootstrap` for the current Aqua session).

## Web

[Open the page](https://h4nn3sul.github.io/mchose-rs/).

Chrome, Edge, Opera and Brave use WebHID. No download. Pick the vendor interface, not the paired mouse.

The page is the narrow black-and-white controls: DPI, polling rate, sensor toggles, sleep, profiles and L7 lighting. It does not draw a mouse.

## Install

Download the portable file for your system from [Releases](https://github.com/H4nn3sUL/mchose-rs/releases). No installer.

- `mchose-windows-x64.exe`
- `mchose-linux-x64`
- `mchose-macos`

On Linux, install `70-mchose.rules` so your user can open the hidraw node, then replug the mouse. `install.sh` does that. The window also needs `libX11`, `libXcursor`, `libXrandr`, `libXi` and `libxkbcommon`. It does not need GTK or a GL driver.

From source:

```sh
cargo build --release --features gui
```

The release build has no console window when you double-click it on Windows. The executable carries the icon.

## Use

```sh
mchose
mchose gui
mchose web
mchose info
mchose show
mchose devices
mchose dpi 1600
mchose rate 8000
mchose --help
```

`mchose` with no arguments opens the window when you start it from a file manager. In a terminal it prints device info, same as `mchose info`. `mchose gui` always opens the window. `--start-hidden` is what "start at login" registers.

The first write saves the original config once. `mchose restore` puts it back. Nothing here writes firmware. A command that prints a result changed the mouse. A command that could not is an error.

## Mice

Matched on vendor ID `0x3837` / `0x5253` and the HID collection.

**L7 family.** Feature reports `0x11` and `0x12`, payload inverted `^ 0xFF`, usage page `0xFF01`. L7, L7 Pro, L7 Ultra, L7 Pro+, L7 Ultra+, M7, M7 Pro, M7 Ultra, A7, A7 Pro, A7 Ultra, A7 V2, K7 Ultra, AX5, A5, and MagDock (`3837:1012`, usage page `0xFF00`).

**G3 family.** 64-byte interrupt frames, `55 <cmd>` / `AA <cmd>`. G3 V2, G3 V2 Pro, G3 A, A7e. If the cable and the dongle are both present, writes to the dongle are refused.

**V3 family.** 64-byte interrupt frames, report id `0x4D`, XOR checksum. A7 V3 and the other V3 models in `PROTOCOL.md`, plus dongles `3837:1014`, `3837:1016`, `3837:1018`. Recovered from the vendor bundle and unit-tested, not yet confirmed on a physical V3 mouse.

A model that does not appear in `mchose devices` should be checked with `mchose devices --debug`.

`PROTOCOL.md` has the frame formats.

## Licence

MIT. See `LICENSE`.

MCHOSE, M HUB and the model names are trademarks of their respective owner and are used here only to say which hardware this software talks to.
