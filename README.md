<div align="center">

<img src="docs/icon.png" width="96" alt="mchose icon">

# mchose-rs

One program for MCHOSE mice. DPI, polling rate, buttons, lighting and MagDock, without the Electron driver.

Unofficial. Not made by, affiliated with, or endorsed by MCHOSE.

[Download 1.3.0](https://github.com/H4nn3sUL/mchose-rs/releases/tag/v1.3.0)

<img src="docs/window.png" width="360" alt="mchose window">

</div>

## What you get

One executable. Double-click it and the window opens. Closing the window leaves it in the tray. From a terminal, the same file takes a command, prints the result, and exits. There is no second executable, no service, no telemetry, and no Zadig driver.

Windows, Linux and macOS. The browser page works in Chromium with no install, and in Firefox when `mchose web` is running.

Settings, the one-time config backup, presets and the frame log live in the app data folder: `%APPDATA%\mchose-rs` on Windows, `~/.config/mchose-rs` elsewhere.

## Window

The layout is the narrow 1.0 window: the mouse name on top, onboard slots, then Buttons, DPI, Lighting, Performance and Other. There is no mouse picture.

Light and Dark are black and white. The choice is saved in `ui.conf`. The first launch is dark.

The window language follows the system the first time, then stays where you set it. English, Deutsch, 中文, Français and Español. The language name 中文 is drawn with a CJK fallback font, so it is not a row of question marks. Commands in the terminal stay English.

## Web

[Open the page](https://h4nn3sul.github.io/mchose-rs/).

Chrome, Edge, Opera and Brave use WebHID. Pick the MCHOSE interface, not the boot mouse. Firefox has no WebHID. Run `mchose web` and open http://127.0.0.1:9847. That local page uses the same protocol code as the desktop program, so Firefox, Safari and the rest work while it is running.

The page is the narrow black-and-white controls: DPI, polling rate, sensor toggles, sleep, profiles and L7 lighting. It does not draw a mouse.

## Install

Download the zip for your system from [Releases](https://github.com/H4nn3sUL/mchose-rs/releases).

- `mchose-rs-windows-x64.zip` contains `mchose.exe`
- `mchose-rs-linux-x64.zip` contains `mchose` and the udev rule
- `mchose-rs-macos-arm64.zip` and `mchose-rs-macos-x64.zip` contain `mchose`

On Linux, install `70-mchose.rules` so your user can open the hidraw node, then replug the mouse. `install.sh` does that.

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
