<div align="center">

<img src="docs/icon.png" width="96" alt="mchose-rs icon">

# mchose-rs

A native Windows app for MCHOSE mice. DPI, polling rate, buttons, lighting and MagDock, without the Electron driver.

Unofficial. Not made by, affiliated with, or endorsed by MCHOSE.

[Download 1.1.0](https://github.com/H4nn3sUL/mchose-rs/releases/tag/v1.1.0)

</div>

## What you get

`mchose-gui.exe` is one window. Closing it leaves the app in the tray. `mchose.exe` is the same settings from a terminal, and it exits when the command finishes. There is no service, no telemetry, and no Zadig driver.

Settings, the one-time config backup, presets and the frame log live in `%APPDATA%\mchose-rs`.

This build is Windows only.

## Interface

1.0 was a narrow dark window. 1.1 is a wider layout: the mouse stays on the left, settings on the right. Light is the default. Dark is one click. The silhouette is drawn, not a bitmap, and can be L7, Compact, or Ergo. The choice is saved in `ui.conf`.

<img src="docs/window.png" width="420" alt="The previous mchose window">

1.1 keeps that same window and puts the mouse, the theme, and the silhouette choice on the left. Light is the default.

## Install

Download `mchose-rs-windows-x64.zip` from [Releases](https://github.com/H4nn3sUL/mchose-rs/releases). It contains `mchose.exe` and `mchose-gui.exe`.

From source:

```sh
cargo build --release --features gui
```

The release GUI has no console window. Both executables carry the icon.

## Use

```sh
mchose info
mchose show
mchose devices
mchose devices --debug
mchose dpi 1600
mchose rate 8000
mchose-gui
mchose-gui --no-tray
```

`--start-hidden` is what "Start with Windows" registers. The tray menu has Show, the three onboard slots, battery, and Quit.

The first write saves the original config once to `%APPDATA%\mchose-rs\config.original.bin`. `mchose restore` puts it back. Nothing here writes firmware. A command that prints a result changed the mouse. A command that could not is an error.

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
