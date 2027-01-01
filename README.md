<div align="center">

<img src="docs/icon.png" width="120" alt="mchose-rs icon">

# mchose-rs

**A native Windows replacement for M HUB.** DPI, polling rate, buttons, lighting and the MagDock, from a CLI or a small window. No Electron, no telemetry, no Zadig, no extra driver.

*Unofficial. Not made by, affiliated with, or endorsed by MCHOSE.*

This release is **Windows only**. The Linux hidraw backend was removed on purpose so the Windows port could not paper over it. Linux and macOS builds are not published and will not compile.

</div>

## Kurz auf Deutsch

`mchose-rs` ersetzt den schweren M-HUB-Treiber unter Windows. ZIP von den [GitHub Releases](https://github.com/H4nn3sUL/mchose-rs/releases) laden, `mchose-gui.exe` starten. Kein Zadig, keine DLL, kein Hintergrunddienst. Einstellungen, Backups und Presets liegen unter `%APPDATA%\mchose-rs`. Das Schließen des Fensters legt die App in den Tray; im Tab **Other** schaltet „Start with Windows“ den HKCU-Run-Key. `mchose devices --debug` listet jedes HID-Interface mit VID, PID, Usage Page und erkanntem Protokoll.

## Supported mice

Matched on vendor ID `0x3837` / `0x5253` and the HID collection, not on a hard-coded model list.

**L7 family** (feature reports `0x11` / `0x12`, payload inverted `^ 0xFF`, usage page `0xFF01`): **L7**, **L7 Pro**, **L7 Ultra**, **L7 Pro+**, **L7 Ultra+**, **M7**, **M7 Pro**, **M7 Ultra**, **A7**, **A7 Pro**, **A7 Ultra**, **A7 V2**, **K7 Ultra**, **AX5**, **A5**, and **MagDock** (`3837:1012`, usage page `0xFF00`).

Verified on an **L7 Pro** (`5253:1020`) and a **K7 Ultra** (dongle `5253:1020`, wired `3837:4150`) with MagDock. The **L7 Ultra+** uses model id `0x4016` and the same L7 frames, including the 8 kHz dongle and the cable.

**G3 family** (64-byte interrupt frames, `55 <cmd>` / `AA <cmd>`): **G3 V2**, **G3 V2 Pro**, **G3 A**, **A7e**. Wired pid `0x418c` is preferred. If the cable and the dongle are both present, writes to the dongle are refused: the dongle keeps a private cache and those writes never reach the mouse.

**V3 family** (64-byte interrupt frames, report id `0x4D`, XOR checksum): **A7 V3**, **A7 V3 Pro**, **A7 V3 Pro+**, **A7 V3 Ultra+**, **K7 V2 Pro+**, **K7 V2 Ultra+**, **A5 V3 Pro**, **A5 V3 Ultra+**, **K5 Pro**, **K5 Ultra**, **R7 Ultra**, **V7**, **G3 V3**, and dongles `3837:1014`, `3837:1016`, `3837:1018`. Recovered from M HUB and unit-tested; not yet confirmed on a physical V3 mouse.

A new model that does not appear in `mchose devices` should be checked with `mchose devices --debug` and an issue.

## Install

Download `mchose-rs-windows-x64.zip` from the [releases page](https://github.com/H4nn3sUL/mchose-rs/releases). It contains `mchose.exe` and `mchose-gui.exe`. No installer and no driver package: hidapi uses the Windows inbox HID driver.

From source, on Windows with Rust:

```sh
cargo build --release --features gui
```

The release GUI has no console window. Both executables carry the icon from `docs/icon.png`.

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

`mchose-gui` starts in the tray when launched with `--start-hidden` (that is what “Start with Windows” registers). Closing the window hides it. The tray menu has Show, the three onboard profile slots, battery, and Quit. `--no-tray` makes close quit instead.

The first write saves the original config once to `%APPDATA%\mchose-rs\config.original.bin`. Presets, local profiles, macros and the frame log live in that same folder. `mchose restore` puts the backup back. Nothing here writes firmware.

Every write is read back. A command that prints a result changed the mouse. A command that could not is an error.

`PROTOCOL.md` documents all three frame formats.

## FAQ

**Does this need Zadig or a custom driver?** No. Opening the vendor collection through hidapi's `windows-native` backend is enough. Replacing the inbox driver would break the mouse as a mouse.

**Does anything stay running?** Only if you leave `mchose-gui` open or in the tray. The CLI exits when the command finishes. There is no service and no telemetry.

**Can it brick the mouse?** No firmware is written. The first write keeps the original config block.

## How we fix

**Root-cause fix, never a band-aid or a hack.** Before proposing a fix, and again before calling it done: name the cause in one sentence, check that the fix holds for every user, machine and vendor (no special-casing, nothing hardcoded for one case), and add the test that fails without it. A stopgap is allowed only when production is down: say it is one, and replace it in the same piece of work.

## Licence

MIT. See `LICENSE`.

MCHOSE, M HUB and the model names are trademarks of their respective owner and are used here only to say which hardware this software talks to.
