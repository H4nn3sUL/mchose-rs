//! One window for the mouse. Everything applies as you touch it.
//!
//! Same narrow layout as 1.0: header, onboard slots, tabs, scroll.
//! Black and white instead of purple, light or dark, five languages.
//! Closing the window hides it in the tray unless `--no-tray` was passed.

include!(concat!(env!("OUT_DIR"), "/tray_icon.rs"));

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use mchose::buttons::{
    self, ButtonBinding, ButtonSlot, DpiAction, Macro, MacroMode, MacroStep, MediaAction,
    MouseAction, ProfileSwitchAction, SystemAction, BUTTON_COUNT, HID_KEYS, HOTKEY_PRESETS,
};
use mchose::device::{Family, Mouse};
use mchose::dock::{self, DockDirection, DockMode, DockState, MagDock, DOCK_PALETTE};
use mchose::g3;
use mchose::hidraw::HidRaw;
use mchose::logln;
use mchose::preset::{self, Preset};
use mchose::profile::{self, LocalProfile, ONBOARD_SLOTS};
use mchose::proto::{self, Config, L7ModelSpec, MouseLight, DPI_STAGES};
use mchose::v3;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

#[path = "slider.rs"]
mod slider;
#[path = "theme.rs"]
mod theme;
#[path = "i18n.rs"]
mod i18n;
use i18n::tr;
use slider::EditableSlider;

const RATES: [u32; 6] = [125, 500, 1000, 2000, 4000, 8000];

use theme::{accent, bad, bg, card_bg, chip_fill, hot, ink, line, muted, on_accent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Buttons,
    Dpi,
    Lighting,
    Performance,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnCat {
    Mouse,
    Dpi,
    Keyboard,
    Hotkeys,
    Media,
    System,
    Profiles,
    Macros,
}

// ------------------------------------------------------------------ worker

#[derive(Clone)]
struct Snapshot {
    present: bool,
    family: Family,
    dpi_min: u16,
    dpi_max: u16,
    rates: &'static [u32],
    lod_labels: &'static [&'static str],
    model: String,
    usb_id: String,
    firmware: String,
    receiver_fw: String,
    link: String,
    online: bool,
    battery: u8,
    charging: bool,
    profile_index: u8,
    profile_names: [String; ONBOARD_SLOTS],
    dpi: [u16; DPI_STAGES],
    dpi_y: [u16; DPI_STAGES],
    enabled_stages: u8,
    split_xy: bool,
    supports_xy: bool,
    stage: u8,
    rate: u8,
    debounce: u8,
    sleep: u8,
    ripple: bool,
    angle_snap: bool,
    motion_sync: bool,
    lod: u8,
    game_mode: u8,
    max_game_mode: u8,
    rotate_deg: i8,
    buttons: [ButtonBinding; BUTTON_COUNT],
    preset: Option<String>,
    dock: Option<DockState>,
    mouse_light: Option<MouseLight>,
    local_profiles: Vec<LocalProfile>,
    local_macros: Vec<Macro>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            present: false,
            family: Family::L7,
            dpi_min: 50,
            dpi_max: 26000,
            rates: &RATES,
            lod_labels: &["1 mm", "2 mm"],
            model: String::new(),
            usb_id: String::new(),
            firmware: String::new(),
            receiver_fw: String::new(),
            link: String::new(),
            online: false,
            battery: 0,
            charging: false,
            profile_index: 0,
            profile_names: [String::new(), String::new(), String::new()],
            dpi: [0; DPI_STAGES],
            dpi_y: [0; DPI_STAGES],
            enabled_stages: 6,
            split_xy: false,
            supports_xy: false,
            stage: 0,
            rate: 0,
            debounce: 0,
            sleep: 0,
            ripple: false,
            angle_snap: false,
            motion_sync: false,
            lod: 0,
            game_mode: 1,
            max_game_mode: 3,
            rotate_deg: 0,
            buttons: [
                ButtonBinding::Default,
                ButtonBinding::Default,
                ButtonBinding::Default,
                ButtonBinding::Default,
                ButtonBinding::Default,
            ],
            preset: None,
            dock: None,
            mouse_light: None,
            local_profiles: Vec::new(),
            local_macros: Vec::new(),
        }
    }
}

enum Cmd {
    Refresh,
    Preset(String),
    ProfileSwitch(u8),
    ProfileRename(u8, String),
    ProfileSaveLocal(String),
    ProfileApplyLocal(String, u8),
    ProfileDeleteLocal(String),
    ProfileExport(String, PathBuf),
    ProfileImport(PathBuf),
    DpiXy {
        stage: usize,
        x: u16,
        y: u16,
    },
    DpiCount(u8),
    DpiSplitToggle(bool),
    DpiReset,
    Stage(u8),
    Rate(u8),
    Debounce(u8),
    Sleep(u8),
    Flags {
        lod_index: u8,
        ripple: bool,
        angle_snap: bool,
        motion_sync: bool,
    },
    GameMode(u8),
    Rotate(i8),
    ButtonSet(ButtonSlot, ButtonBinding),
    ButtonResetAll,
    MacroSave(Macro),
    MacroDelete(String),
    MacroBind(ButtonSlot, String),
    MacroExport(String, PathBuf),
    MacroImport(PathBuf),
    DockWrite(DockState),
    DockSyncBattery,
    DockReset,
    MouseLightWrite(MouseLight),
    Backup(PathBuf),
    Restore(PathBuf),
    FactoryReset,
}

enum Msg {
    State(Box<Snapshot>, Option<String>),
    Error(String),
}

fn worker(rx: Receiver<Cmd>, tx: Sender<Msg>, ctx: egui::Context) {
    while let Ok(cmd) = rx.recv() {
        let mut status: Option<String> = None;
        let result = (|| -> Result<Snapshot, String> {
            // Handle dock-only commands smoothly even if no mouse is touched
            if matches!(cmd, Cmd::DockWrite(_) | Cmd::DockReset | Cmd::DockSyncBattery) {
                let dock = MagDock::open().map_err(str_err)?;
                let m = open()?;
                match &cmd {
                    Cmd::DockWrite(s) => {
                        dock.write_state(s).map_err(str_err)?;
                    }
                    Cmd::DockSyncBattery => {
                        let snap = read_any(&m)?;
                        if !snap.online {
                            return Err(tr("mouse is offline; cannot sync MagDock to battery"));
                        }
                        let cur = dock.read_state().map_err(str_err)?;
                        let target = dock::battery_dock_state(&cur, snap.battery, 10, None);
                        dock.write_state(&target).map_err(str_err)?;
                        status = Some(i18n::fill(
                            "MagDock synced to battery ({0}% -> {1} {2})",
                            &[
                                &snap.battery.to_string(),
                                &target.mode.to_string(),
                                &dock::format_hex_color(target.color),
                            ],
                        ));
                    }
                    Cmd::DockReset => {
                        dock.reset().map_err(str_err)?;
                        status = Some(tr("MagDock lighting reset"));
                    }
                    _ => {}
                }
                return read_any(&m);
            }

            let m = open()?;
            match m.family {
                Family::L7 => {
                    let dev = &m.dev;
                    let id = proto::identity(dev).map_err(str_err)?;
                    let spec = proto::model_spec(id.pid, &m.name);
                    match &cmd {
                        Cmd::Refresh => {}
                        Cmd::Preset(name) => {
                            let p = preset::get(name)
                                .ok_or_else(|| format!("no preset {name:?}"))?;
                            let fw = proto::version_string(dev).unwrap_or_default();
                            preset::apply_with_max_game_mode(dev, &p, spec.max_game_mode(&fw))
                                .map_err(str_err)?;
                        }
                        Cmd::ProfileSwitch(slot) => {
                            proto::set_profile(dev, *slot).map_err(str_err)?;
                            thread::sleep(std::time::Duration::from_millis(100));
                        }
                        Cmd::ProfileRename(slot, name) => {
                            proto::write_profile_name(dev, *slot, name).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Profile {0} renamed",
                                &[&(slot + 1).to_string()],
                            ));
                        }
                        Cmd::ProfileSaveLocal(name) => {
                            let p = profile::capture_from_mouse(dev, spec, name).map_err(str_err)?;
                            profile::save_profile(&p).map_err(str_err)?;
                            status = Some(i18n::fill("Saved profile {0}", &[name]));
                        }
                        Cmd::ProfileApplyLocal(name, slot) => {
                            let p = profile::load_profile(name).map_err(str_err)?;
                            profile::apply_to_onboard(dev, spec, *slot, &p).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Loaded {0} into slot {1}",
                                &[name, &(slot + 1).to_string()],
                            ));
                        }
                        Cmd::ProfileDeleteLocal(name) => {
                            profile::delete_profile(name).map_err(str_err)?;
                            status = Some(i18n::fill("Deleted profile {0}", &[name]));
                        }
                        Cmd::ProfileExport(name, path) => {
                            let p = profile::load_profile(name).map_err(str_err)?;
                            profile::export_file(&p, path).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Exported to {0}",
                                &[&path.display().to_string()],
                            ));
                        }
                        Cmd::ProfileImport(path) => {
                            let p = profile::import_file(path).map_err(str_err)?;
                            profile::save_profile(&p).map_err(str_err)?;
                            status = Some(i18n::fill("Imported profile {0}", &[&p.name]));
                        }
                        Cmd::DpiXy { stage, x, y } => {
                            let cur = Config::read(dev).map_err(str_err)?;
                            let mut xs = cur.dpi_all();
                            let mut ys = cur.dpi_y_all();
                            xs[*stage] = (*x).clamp(proto::DPI_MIN, spec.dpi_max);
                            ys[*stage] = (*y).clamp(proto::DPI_MIN, spec.dpi_max);
                            if cur.supports_xy_dpi() {
                                proto::set_dpi_xy(
                                    dev,
                                    cur.wireless_dpi_stage(),
                                    cur.enabled_stages(),
                                    &xs,
                                    &ys,
                                )
                                .map_err(str_err)?;
                            } else {
                                edit_l7(dev, |c| c.set_dpi_xy(*stage, xs[*stage], ys[*stage]))?;
                            }
                        }
                        Cmd::DpiCount(count) => {
                            let cur = Config::read(dev).map_err(str_err)?;
                            let c = (*count).clamp(1, DPI_STAGES as u8);
                            let active = cur.wireless_dpi_stage().min(c - 1);
                            proto::set_dpi_xy(dev, active, c, &cur.dpi_all(), &cur.dpi_y_all())
                                .map_err(str_err)?;
                        }
                        Cmd::DpiSplitToggle(enable) => {
                            if !*enable {
                                let cur = Config::read(dev).map_err(str_err)?;
                                let xs = cur.dpi_all();
                                proto::set_dpi_xy(
                                    dev,
                                    cur.wireless_dpi_stage(),
                                    cur.enabled_stages(),
                                    &xs,
                                    &xs,
                                )
                                .map_err(str_err)?;
                            }
                        }
                        Cmd::DpiReset => {
                            let d = spec.default_dpi;
                            proto::set_dpi_xy(dev, 2, DPI_STAGES as u8, &d, &d).map_err(str_err)?;
                            status = Some(tr("DPI reset to defaults"));
                        }
                        Cmd::Stage(n) => edit_l7(dev, |c| c.set_dpi_stage(*n))?,
                        Cmd::Rate(index) => {
                            proto::set_report_rate(dev, *index, *index).map_err(str_err)?;
                        }
                        Cmd::Debounce(ms) => {
                            proto::set_debounce(dev, *ms).map_err(str_err)?;
                        }
                        Cmd::Sleep(min) => {
                            proto::set_sleep(dev, *min).map_err(str_err)?;
                        }
                        Cmd::Flags {
                            lod_index,
                            ripple,
                            angle_snap,
                            motion_sync,
                        } => {
                            let wire = spec.lod.index_to_wire(*lod_index);
                            proto::set_sensor_settings(
                                dev,
                                wire,
                                Some(*ripple),
                                Some(*angle_snap),
                                Some(*motion_sync),
                                None,
                                None,
                            )
                            .map_err(str_err)?;
                        }
                        Cmd::GameMode(mode) => {
                            let fw = proto::version_string(dev).unwrap_or_default();
                            let clamped = spec.clamp_game_mode(&fw, *mode);
                            proto::set_game_mode(dev, clamped).map_err(str_err)?;
                        }
                        Cmd::Rotate(deg) => {
                            proto::set_rotation(dev, *deg).map_err(str_err)?;
                        }
                        Cmd::ButtonSet(slot, binding) => {
                            buttons::set_button(dev, *slot, binding).map_err(str_err)?;
                        }
                        Cmd::ButtonResetAll => {
                            proto::reset_buttons(dev).map_err(str_err)?;
                            thread::sleep(std::time::Duration::from_millis(120));
                            status = Some(tr("Buttons restored to defaults"));
                        }
                        Cmd::MacroSave(mac) => {
                            buttons::save_macro(mac).map_err(str_err)?;
                            status = Some(i18n::fill("Saved macro {0}", &[&mac.name]));
                        }
                        Cmd::MacroDelete(name) => {
                            buttons::delete_macro(name).map_err(str_err)?;
                            status = Some(i18n::fill("Deleted macro {0}", &[name]));
                        }
                        Cmd::MacroBind(slot, name) => {
                            let mac = buttons::load_macro(name).map_err(str_err)?;
                            buttons::upload_macro(dev, *slot, &mac).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Bound {0} to {1}",
                                &[name, &tr(slot.label())],
                            ));
                        }
                        Cmd::MacroExport(name, path) => {
                            let mac = buttons::load_macro(name).map_err(str_err)?;
                            buttons::export_macro(&mac, path).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Exported macro to {0}",
                                &[&path.display().to_string()],
                            ));
                        }
                        Cmd::MacroImport(path) => {
                            let mac = buttons::import_macro(path).map_err(str_err)?;
                            buttons::save_macro(&mac).map_err(str_err)?;
                            status = Some(i18n::fill("Imported macro {0}", &[&mac.name]));
                        }
                        Cmd::MouseLightWrite(l) => {
                            proto::write_mouse_light(dev, l).map_err(str_err)?;
                        }
                        Cmd::Backup(path) => {
                            let c = Config::read(dev).map_err(str_err)?;
                            if let Some(dir) = path.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            std::fs::write(path, c.body).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Backup saved to {0}",
                                &[&path.display().to_string()],
                            ));
                        }
                        Cmd::Restore(path) => {
                            let raw = std::fs::read(path).map_err(str_err)?;
                            if raw.len() != 63 {
                                return Err(i18n::fill(
                                    "expected 63-byte config, got {0}",
                                    &[&raw.len().to_string()],
                                ));
                            }
                            let mut c = Config::read(dev).map_err(str_err)?;
                            c.body.copy_from_slice(&raw);
                            c.write(dev).map_err(str_err)?;
                            proto::confirm(dev, &c).map_err(str_err)?;
                            status = Some(i18n::fill(
                                "Restored from {0}",
                                &[&path.display().to_string()],
                            ));
                        }
                        Cmd::FactoryReset => {
                            proto::factory_reset(dev).map_err(str_err)?;
                            thread::sleep(std::time::Duration::from_millis(200));
                            status = Some(tr("Active onboard profile reset to factory defaults"));
                        }
                        Cmd::DockWrite(_) | Cmd::DockSyncBattery | Cmd::DockReset => {}
                    }
                    read_l7(&m, &id, spec)
                }
                Family::G3 => {
                    match &cmd {
                        Cmd::Refresh | Cmd::GameMode(_) | Cmd::Rotate(_) => {}
                        Cmd::Preset(name) => {
                            let p = preset::get(name)
                                .ok_or_else(|| format!("no preset {name:?}"))?;
                            edit_g3(&m, |c| c.apply_preset(&p))?;
                        }
                        Cmd::DpiXy { stage, x, .. } => edit_g3(&m, |c| {
                            if *stage < g3::DPI_STAGES {
                                c.dpi[*stage] = (*x).clamp(g3::DPI_MIN, g3::DPI_MAX);
                            }
                        })?,
                        Cmd::Stage(n) => edit_g3(&m, |c| c.dpi_index = (*n).min(c.dpi_count - 1))?,
                        Cmd::Rate(index) => {
                            edit_g3(&m, |c| c.rate = (*index).min(g3::RATES.len() as u8 - 1))?
                        }
                        Cmd::Debounce(ms) => edit_g3(&m, |c| c.debounce_ms = (*ms).min(30))?,
                        Cmd::Sleep(min) => edit_g3(&m, |c| c.sleep_min = (*min).min(100))?,
                        Cmd::Flags {
                            lod_index,
                            angle_snap,
                            ..
                        } => edit_g3(&m, |c| {
                            c.lod = if *lod_index == 0 { 1 } else { 2 };
                            c.sensor = if *angle_snap {
                                c.sensor | 1
                            } else {
                                c.sensor & !1
                            };
                        })?,
                        _ => {}
                    }
                    read_g3(&m)
                }
                Family::V3 => {
                    let spec = v3::model_spec(m.pid, &m.name);
                    match &cmd {
                        Cmd::Refresh => {}
                        Cmd::Preset(name) => {
                            let p = preset::get(name)
                                .ok_or_else(|| format!("no preset {name:?}"))?;
                            backup_v3_once(&m)?;
                            v3::apply_preset(&m, &p).map_err(str_err)?;
                        }
                        Cmd::ProfileSwitch(slot) => {
                            v3::set_profile(&m.dev, *slot).map_err(str_err)?;
                        }
                        Cmd::DpiXy { stage, x, y } => {
                            let cx = (*x).clamp(v3::DPI_MIN, spec.dpi_max);
                            let cy = (*y).clamp(v3::DPI_MIN, spec.dpi_max);
                            edit_v3_dpi(&m, |d| {
                                if *stage < v3::DPI_STAGES {
                                    d.dpi[*stage] = cx;
                                    d.dpi_y[*stage] = cy;
                                }
                            })?;
                        }
                        Cmd::Stage(n) => {
                            edit_v3_dpi(&m, |d| d.dpi_index = (*n).min(d.dpi_count - 1))?;
                            let _ = v3::edit_common(&m, |c| c.dpi_index = *n);
                        }
                        Cmd::Rate(index) => {
                            let idx = (*index).min(spec.rates.len() as u8 - 1);
                            edit_v3_common(&m, |c| {
                                c.usb_rate = idx;
                                c.wireless_rate = idx;
                            })?;
                        }
                        Cmd::Debounce(ms) => {
                            let v = (*ms).min(30);
                            edit_v3_common(&m, |c| {
                                c.left_debounce_ms = v;
                                c.right_debounce_ms = v;
                            })?;
                        }
                        Cmd::Sleep(min) => {
                            let v = (*min).min(60);
                            edit_v3_common(&m, |c| c.set_sleep_minutes(v))?;
                        }
                        Cmd::Flags {
                            lod_index,
                            ripple,
                            angle_snap,
                            motion_sync,
                        } => {
                            edit_v3_common(&m, |c| {
                                c.set_perf_flags(*ripple, *angle_snap, *motion_sync);
                                if spec.lod != v3::LodKind::FiveStep {
                                    c.set_sensor_lod_index(spec.lod, *lod_index);
                                }
                            })?;
                            if spec.lod == v3::LodKind::FiveStep {
                                v3::set_lod(&m, *lod_index).map_err(str_err)?;
                            }
                        }
                        Cmd::GameMode(mode) => {
                            edit_v3_common(&m, |c| c.set_game_mode(*mode))?;
                        }
                        _ => {}
                    }
                    read_v3(&m)
                }
            }
        })();
        let msg = match result {
            Ok(s) => Msg::State(Box::new(s), status),
            Err(e) => Msg::Error(e),
        };
        let _ = tx.send(msg);
        ctx.request_repaint();
    }
}

fn read_any(m: &Mouse) -> Result<Snapshot, String> {
    match m.family {
        Family::L7 => {
            let id = proto::identity(&m.dev).map_err(str_err)?;
            let spec = proto::model_spec(id.pid, &m.name);
            read_l7(m, &id, spec)
        }
        Family::G3 => read_g3(m),
        Family::V3 => read_v3(m),
    }
}

fn str_err(e: std::io::Error) -> String {
    e.to_string()
}

fn open() -> Result<Mouse, String> {
    mchose::device::open().map_err(str_err)
}

fn edit_l7<F: Fn(&mut Config)>(dev: &HidRaw, change: F) -> Result<(), String> {
    let mut c = Config::read(dev).map_err(str_err)?;
    change(&mut c);
    c.write(dev).map_err(str_err)?;
    proto::confirm(dev, &c).map_err(str_err)?;
    Ok(())
}

fn edit_g3<F: Fn(&mut g3::Config)>(m: &Mouse, change: F) -> Result<(), String> {
    if let Some(path) = g3::backup_once(&m.dev).map_err(str_err)? {
        logln!("gui: saved the original G3 config to {}", path.display());
    }
    g3::edit(m, change).map_err(str_err)?;
    Ok(())
}

fn read_g3(m: &Mouse) -> Result<Snapshot, String> {
    let c = g3::Config::read(&m.dev).map_err(str_err)?;
    if c.stub {
        return Err(
            "this node is not serving the mouse's live config; plug the mouse in with the cable"
                .into(),
        );
    }
    let wired = m.pid == 0x418c;
    let (battery, charging) = g3::battery(&m.dev).unwrap_or((0, false));
    let preset = preset::all()
        .into_iter()
        .find(|(_, p)| c.matches_preset(p))
        .map(|(n, _)| n);
    Ok(Snapshot {
        present: true,
        family: Family::G3,
        dpi_min: g3::DPI_MIN,
        dpi_max: g3::DPI_MAX,
        rates: &g3::RATES,
        lod_labels: &["1 mm", "2 mm"],
        model: m.name.clone(),
        usb_id: format!("{:04x}:{:04x}", m.vid, m.pid),
        firmware: g3::version(&m.dev).unwrap_or_default(),
        link: if wired { "wired" } else { "2.4 GHz" }.into(),
        online: wired || g3::online(&m.dev).unwrap_or(1) != 0,
        battery,
        charging,
        dpi: c.dpi,
        dpi_y: c.dpi,
        enabled_stages: c.dpi_count,
        stage: c.dpi_index,
        rate: c.rate,
        debounce: c.debounce_ms,
        sleep: c.sleep_min,
        angle_snap: c.sensor & 1 != 0,
        lod: if c.lod == 2 { 1 } else { 0 },
        preset,
        dock: MagDock::open().ok().and_then(|d| d.read_state().ok()),
        ..Default::default()
    })
}

fn backup_v3_once(m: &Mouse) -> Result<(), String> {
    if let Some(path) = v3::backup_once(m).map_err(str_err)? {
        logln!("gui: saved the original V3 config to {}", path.display());
    }
    Ok(())
}

fn edit_v3_common<F: Fn(&mut v3::CommonConfig)>(m: &Mouse, change: F) -> Result<(), String> {
    backup_v3_once(m)?;
    v3::edit_common(m, change).map_err(str_err)?;
    Ok(())
}

fn edit_v3_dpi<F: Fn(&mut v3::DpiConfig)>(m: &Mouse, change: F) -> Result<(), String> {
    backup_v3_once(m)?;
    v3::edit_dpi(m, change).map_err(str_err)?;
    Ok(())
}

fn read_v3(m: &Mouse) -> Result<Snapshot, String> {
    let spec = v3::model_spec(m.pid, &m.name);
    let info = v3::info(&m.dev).map_err(str_err)?;
    let full = v3::FullConfig::read(m).map_err(str_err)?;
    let wired = !v3::is_dongle(m.pid);
    let preset = preset::all()
        .into_iter()
        .find(|(_, p)| full.matches_preset(p, spec))
        .map(|(n, _)| n);
    Ok(Snapshot {
        present: true,
        family: Family::V3,
        dpi_min: v3::DPI_MIN,
        dpi_max: spec.dpi_max,
        rates: spec.rates,
        lod_labels: spec.lod_labels(),
        model: m.name.clone(),
        usb_id: format!("{:04x}:{:04x}", m.vid, m.pid),
        firmware: v3::version(&m.dev, 0)
            .map(|v| format!("V{v}"))
            .unwrap_or_default(),
        receiver_fw: if wired {
            String::new()
        } else {
            v3::version(&m.dev, 1)
                .map(|v| format!("V{v}"))
                .unwrap_or_default()
        },
        link: if wired { "wired" } else { "2.4 GHz" }.into(),
        online: wired || info.connect_status != 0 || info.battery > 0,
        battery: info.battery,
        charging: info.charging,
        profile_index: full.common.profile_index,
        dpi: full.dpi.dpi,
        dpi_y: full.dpi.dpi_y,
        enabled_stages: full.dpi.dpi_count,
        stage: full.dpi.dpi_index,
        rate: full.common.wireless_rate,
        debounce: full.common.left_debounce_ms,
        sleep: full.common.effective_sleep_min(),
        ripple: full.common.ripple(),
        angle_snap: full.common.angle_snap(),
        motion_sync: full.common.motion_sync(),
        lod: full.lod_index,
        game_mode: full.common.game_mode(),
        max_game_mode: 3,
        rotate_deg: full.common.rotate_val * 4,
        preset,
        dock: MagDock::open().ok().and_then(|d| d.read_state().ok()),
        ..Default::default()
    })
}

fn read_l7(m: &Mouse, id: &proto::Identity, spec: L7ModelSpec) -> Result<Snapshot, String> {
    let dev = &m.dev;
    let c = Config::read(dev).map_err(str_err)?;
    let (ripple, angle_snap, motion_sync) = c.perf_flags();
    let dpi = c.dpi_all();
    let dpi_y = c.dpi_y_all();
    let lod_wire = c.lod_wire();
    let lod_index = spec.lod.wire_to_index(lod_wire);
    let game_mode = c.sensor_game_mode();
    let stage = c.wireless_dpi_stage().min(DPI_STAGES as u8 - 1);
    let live = Preset {
        stage,
        dpi: dpi[stage as usize],
        rate_hz: proto::rate_hz(c.wireless_rate_index()).unwrap_or(0),
        lod: if lod_wire == 2 { 1 } else { 0 },
        motion_sync,
        ripple,
        angle_snap,
        debounce_ms: c.debounce_ms(),
        sleep_min: c.sleep_minutes(),
        game_mode,
    };
    let firmware = proto::version_string(dev).unwrap_or_default();
    let max_game_mode = spec.max_game_mode(&firmware);
    let preset = preset::all()
        .into_iter()
        .find(|(_, p)| p.matches_live(&live, max_game_mode))
        .map(|(n, _)| n);
    let receiver_fw = if id.connect_mode == 1 {
        proto::receiver_version_string(dev).unwrap_or_default()
    } else {
        String::new()
    };
    let profile_names = profile::onboard_names(dev);
    let btns = buttons::buttons_from_config(&c, Some(dev));
    let dock = MagDock::open().ok().and_then(|d| d.read_state().ok());
    let mouse_light = if L7ModelSpec::has_mouse_dock_rgb(id.pid, m.pid) {
        proto::read_mouse_light(dev).ok()
    } else {
        None
    };
    Ok(Snapshot {
        present: true,
        family: Family::L7,
        dpi_min: proto::DPI_MIN_UI,
        dpi_max: spec.dpi_max,
        rates: spec.rates,
        lod_labels: spec.lod.labels(),
        model: spec.name.into(),
        usb_id: format!("{:04x}:{:04x} (internal {:04x}:{:04x})", m.vid, m.pid, id.vid, id.pid),
        firmware,
        receiver_fw,
        link: match id.connect_mode {
            0 => "wired",
            1 => "2.4 GHz",
            2 => "bluetooth",
            _ => "unknown",
        }
        .into(),
        online: id.connected,
        battery: id.battery,
        charging: id.charging != 0,
        profile_index: c.profile(),
        profile_names,
        dpi,
        dpi_y,
        enabled_stages: c.enabled_stages().clamp(1, DPI_STAGES as u8),
        split_xy: c.has_split_xy(),
        supports_xy: c.supports_xy_dpi(),
        stage,
        rate: c.wireless_rate_index(),
        debounce: c.debounce_ms(),
        sleep: c.sleep_minutes(),
        ripple,
        angle_snap,
        motion_sync,
        lod: lod_index,
        game_mode,
        max_game_mode,
        rotate_deg: c.rotate_deg(),
        buttons: btns,
        preset,
        dock,
        mouse_light,
        local_profiles: profile::list_profiles(),
        local_macros: buttons::list_macros(),
    })
}

// --------------------------------------------------------------------- app

struct App {
    tx: Sender<Cmd>,
    rx: Receiver<Msg>,
    state: Snapshot,
    error: Option<String>,
    status: Option<String>,
    busy: bool,
    pending: Option<Cmd>,
    tab: Tab,
    // DPI state
    local_split_xy: bool,
    // Buttons tab state
    selected_slot: ButtonSlot,
    btn_cat: BtnCat,
    btn_search: String,
    custom_hotkey: String,
    // Macro editor state
    macro_name: String,
    macro_mode: MacroMode,
    macro_steps_text: String,
    macro_file_path: String,
    // Lighting scratch state
    dock_draft: Option<DockState>,
    // Other tab state
    rename_buf: [String; ONBOARD_SLOTS],
    new_profile_name: String,
    profile_file_path: String,
    backup_path: String,
    confirm_factory_reset: bool,
    tray: Option<tray_icon::TrayIcon>,
    tray_rx: Receiver<TrayAction>,
    tray_enabled: bool,
    quit: bool,
    hide_on_first_frame: bool,
    autostart: bool,
}

impl App {
    fn new(ctx: &egui::Context, launch: Launch) -> Self {
        let (cmd_tx, cmd_rx) = channel();
        let (msg_tx, msg_rx) = channel();
        let c = ctx.clone();
        thread::spawn(move || worker(cmd_rx, msg_tx, c));
        let _ = cmd_tx.send(Cmd::Refresh);
        let (tray, tray_rx, tray_error) = if launch.tray {
            match install_tray(ctx.clone()) {
                Ok((icon, rx)) => (Some(icon), rx, None),
                Err(e) => (None, channel().1, Some(e)),
            }
        } else {
            (None, channel().1, None)
        };
        Self {
            tx: cmd_tx,
            rx: msg_rx,
            state: Snapshot::default(),
            status: None,
            busy: true,
            pending: None,
            tab: Tab::Performance,
            local_split_xy: false,
            selected_slot: ButtonSlot::Back,
            btn_cat: BtnCat::Mouse,
            btn_search: String::new(),
            custom_hotkey: String::new(),
            macro_name: String::new(),
            macro_mode: MacroMode::Once,
            macro_steps_text: "tap:F delay:50 tap:G".into(),
            macro_file_path: String::new(),
            dock_draft: None,
            rename_buf: [String::new(), String::new(), String::new()],
            new_profile_name: String::new(),
            profile_file_path: String::new(),
            backup_path: String::new(),
            confirm_factory_reset: false,
            tray,
            tray_rx,
            tray_enabled: launch.tray,
            quit: false,
            hide_on_first_frame: launch.start_hidden && launch.tray,
            autostart: autostart_enabled(),
            error: tray_error,
        }
    }

    fn send(&mut self, cmd: Cmd) {
        if self.busy {
            self.pending = Some(cmd);
            return;
        }
        self.busy = true;
        let _ = self.tx.send(cmd);
    }

    fn drain(&mut self) {
        let mut got = false;
        while let Ok(msg) = self.rx.try_recv() {
            got = true;
            self.busy = false;
            match msg {
                Msg::State(s, st) => {
                    self.local_split_xy = s.split_xy || self.local_split_xy;
                    self.dock_draft = s.dock.clone();
                    for i in 0..ONBOARD_SLOTS {
                        if self.rename_buf[i].is_empty() && !s.profile_names[i].is_empty() {
                            self.rename_buf[i] = s.profile_names[i].clone();
                        }
                    }
                    self.state = *s;
                    self.error = None;
                    self.sync_tray_menu();
                    if st.is_some() {
                        self.status = st;
                    }
                }
                Msg::Error(e) => {
                    logln!("gui: {e}");
                    self.error = Some(e);
                }
            }
        }
        if got {
            if let Some(cmd) = self.pending.take() {
                self.busy = true;
                let _ = self.tx.send(cmd);
            }
        }
    }

    fn sync_tray_menu(&self) {
        if let Some(icon) = &self.tray {
            icon.set_menu(Some(Box::new(tray_menu(&self.state))));
        }
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        while let Ok(action) = self.tray_rx.try_recv() {
            match action {
                TrayAction::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::Quit => {
                    self.quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                TrayAction::Profile(slot) => self.send(Cmd::ProfileSwitch(slot)),
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain();
        self.poll_tray(ui.ctx());
        if self.hide_on_first_frame {
            self.hide_on_first_frame = false;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if self.tray.is_some() && !self.quit && ui.ctx().input(|i| i.viewport().close_requested()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        theme::apply(ui.ctx());
        Frame::new()
            .fill(bg())
            .inner_margin(Margin::symmetric(24, 20))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                self.header(ui);
                self.appearance_row(ui);
                if let Some(e) = self.error.clone() {
                    self.notice(ui, &e, bad());
                } else if let Some(s) = self.status.clone() {
                    self.notice(ui, &s, hot());
                }
                if !self.state.present {
                    ui.add_space(10.0);
                    ui.label(RichText::new(tr("Reading the mouse…")).color(muted()));
                    return;
                }
                ui.add_space(4.0);
                if self.state.family != Family::G3 {
                    self.onboard_strip(ui);
                }
                self.tab_bar(ui);
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                        match self.tab {
                            Tab::Buttons => self.buttons_tab(ui),
                            Tab::Dpi => self.dpi_tab(ui),
                            Tab::Lighting => self.lighting_tab(ui),
                            Tab::Performance => self.performance_tab(ui),
                            Tab::Other => self.other_tab(ui),
                        }
                    });
            });
    }
}

impl App {
    fn appearance_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if chip(ui, "Light", theme::is_light(), 72.0).clicked() {
                theme::set_light(true);
                save_appearance();
            }
            if chip(ui, "Dark", !theme::is_light(), 72.0).clicked() {
                theme::set_light(false);
                save_appearance();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("lang")
                    .width(108.0)
                    .selected_text(i18n::lang().native_name())
                    .show_ui(ui, |ui| {
                        for lang in i18n::Lang::ALL {
                            if ui
                                .selectable_label(i18n::lang() == lang, lang.native_name())
                                .clicked()
                            {
                                i18n::set_lang(lang);
                                install_font(ui.ctx());
                                save_appearance();
                            }
                        }
                    });
            });
        });
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if self.state.present {
                    self.state.model.as_str()
                } else {
                    "mchose"
                })
                .color(ink())
                .size(18.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.busy {
                    ui.add(egui::Spinner::new().size(12.0).color(muted()));
                    ui.add_space(6.0);
                }
                if self.state.present {
                    if chip(ui, "Refresh", false, 64.0).clicked() {
                        self.send(Cmd::Refresh);
                    }
                    ui.add_space(6.0);
                    let battery = if self.state.charging {
                        format!("{}% {}", self.state.battery, tr("charging"))
                    } else {
                        format!("{}%", self.state.battery)
                    };
                    ui.label(RichText::new(battery).color(muted()).size(12.0));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tr(&self.state.link))
                            .color(if self.state.online { theme::good() } else { bad() })
                            .size(12.0),
                    );
                }
            });
        });
        if self.state.present && !self.state.firmware.is_empty() {
            let fw = if self.state.receiver_fw.is_empty() {
                format!("{} {}", tr("firmware"), self.state.firmware)
            } else {
                format!(
                    "{} {} · {} {}",
                    tr("Mouse FW"),
                    self.state.firmware,
                    tr("Receiver FW"),
                    self.state.receiver_fw
                )
            };
            ui.label(RichText::new(fw).color(muted()).size(11.0));
        }
    }

    fn notice(&self, ui: &mut egui::Ui, text: &str, color: Color32) {
        card(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(12.5));
        });
    }

    fn onboard_strip(&mut self, ui: &mut egui::Ui) {
        let width = share(ui, ONBOARD_SLOTS);
        let mut switch_to = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for i in 0..ONBOARD_SLOTS {
                let raw = &self.state.profile_names[i];
                let label = if raw.is_empty() {
                    format!("{} {}", tr("Profile"), i + 1)
                } else {
                    raw.clone()
                };
                let active = self.state.profile_index == i as u8;
                if chip(ui, &label, active, width).clicked() && !active {
                    switch_to = Some(i as u8);
                }
            }
        });
        if let Some(slot) = switch_to {
            self.send(Cmd::ProfileSwitch(slot));
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let mut tabs = Vec::new();
        if self.state.family == Family::L7 {
            tabs.push((Tab::Buttons, "Buttons"));
        }
        tabs.push((Tab::Dpi, "DPI"));
        if self.state.dock.is_some() || self.state.mouse_light.is_some() {
            tabs.push((Tab::Lighting, "Lighting"));
        }
        tabs.push((Tab::Performance, "Performance"));
        tabs.push((Tab::Other, "Other"));

        if !tabs.iter().any(|(t, _)| *t == self.tab) {
            self.tab = Tab::Performance;
        }
        let width = share(ui, tabs.len());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (t, label) in tabs {
                if chip(ui, label, self.tab == t, width).clicked() {
                    self.tab = t;
                }
            }
        });
    }

    // --------------------------------------------------------- Tab: Buttons

    fn buttons_tab(&mut self, ui: &mut egui::Ui) {
        section(ui, "Mouse buttons");
        card(ui, |ui| {
            for slot in ButtonSlot::ALL {
                let binding = self.state.buttons[slot.index()].clone();
                let selected = self.selected_slot == slot;
                ui.horizontal(|ui| {
                    if chip(ui, slot.label(), selected, 96.0).clicked() {
                        self.selected_slot = slot;
                    }
                    ui.label(
                        RichText::new(binding_text(&binding, slot))
                            .color(if selected { hot() } else { ink() })
                            .size(13.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if chip(ui, "Disable", binding == ButtonBinding::Disabled, 62.0).clicked() {
                            self.send(Cmd::ButtonSet(slot, ButtonBinding::Disabled));
                        }
                        if chip(ui, "Reset", binding == ButtonBinding::Default, 54.0).clicked() {
                            self.send(Cmd::ButtonSet(slot, ButtonBinding::Default));
                        }
                    });
                });
            }
            ui.add_space(6.0);
            if chip(ui, "Restore all defaults", false, ui.available_width()).clicked() {
                self.send(Cmd::ButtonResetAll);
            }
        });

        ui.add_space(8.0);
        section(ui, &format!("{} {}", tr("Assign to"), tr(self.selected_slot.label())));
        card(ui, |ui| {
            let cats = [
                (BtnCat::Mouse, "Mouse"),
                (BtnCat::Dpi, "DPI"),
                (BtnCat::Keyboard, "Keys"),
                (BtnCat::Hotkeys, "Hotkeys"),
                (BtnCat::Media, "Media"),
                (BtnCat::System, "System"),
                (BtnCat::Profiles, "Profiles"),
                (BtnCat::Macros, "Macros"),
            ];
            let w = share(ui, 4);
            egui::Grid::new("btn_cats")
                .spacing(Vec2::new(GAP, GAP))
                .show(ui, |ui| {
                    for (i, (c, label)) in cats.iter().enumerate() {
                        if chip(ui, label, self.btn_cat == *c, w).clicked() {
                            self.btn_cat = *c;
                        }
                        if i == 3 {
                            ui.end_row();
                        }
                    }
                });
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.btn_search)
                    .hint_text(tr("Filter actions…"))
                    .desired_width(f32::INFINITY),
            );
            let q = self.btn_search.to_lowercase();
            let slot = self.selected_slot;

            ui.add_space(6.0);
            match self.btn_cat {
                BtnCat::Mouse => {
                    for a in MouseAction::ALL {
                        if q.is_empty() || action_matches(a.label(), &q) {
                            if chip(ui, a.label(), false, ui.available_width()).clicked() {
                                self.send(Cmd::ButtonSet(slot, ButtonBinding::Mouse(a)));
                            }
                        }
                    }
                }
                BtnCat::Dpi => {
                    for a in DpiAction::ALL {
                        if q.is_empty() || action_matches(a.label(), &q) {
                            if chip(ui, a.label(), false, ui.available_width()).clicked() {
                                self.send(Cmd::ButtonSet(slot, ButtonBinding::Dpi(a)));
                            }
                        }
                    }
                }
                BtnCat::Media => {
                    for a in MediaAction::ALL {
                        if q.is_empty() || action_matches(a.label(), &q) {
                            if chip(ui, a.label(), false, ui.available_width()).clicked() {
                                self.send(Cmd::ButtonSet(slot, ButtonBinding::Media(a)));
                            }
                        }
                    }
                }
                BtnCat::System => {
                    for a in SystemAction::ALL {
                        if q.is_empty() || action_matches(a.label(), &q) {
                            if chip(ui, a.label(), false, ui.available_width()).clicked() {
                                self.send(Cmd::ButtonSet(slot, ButtonBinding::System(a)));
                            }
                        }
                    }
                }
                BtnCat::Profiles => {
                    for a in ProfileSwitchAction::ALL {
                        if q.is_empty() || action_matches(a.label(), &q) {
                            if chip(ui, a.label(), false, ui.available_width()).clicked() {
                                self.send(Cmd::ButtonSet(slot, ButtonBinding::ProfileSwitch(a)));
                            }
                        }
                    }
                }
                BtnCat::Hotkeys => {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.custom_hotkey)
                                .hint_text(tr("e.g. Ctrl+Shift+Esc"))
                                .desired_width((ui.available_width() - 80.0).max(120.0)),
                        );
                        if chip(ui, "Apply", false, 68.0).clicked() {
                            match buttons::parse_hotkey(&self.custom_hotkey) {
                                Ok((mods, key)) => {
                                    self.send(Cmd::ButtonSet(
                                        slot,
                                        ButtonBinding::Keyboard { mods, key },
                                    ));
                                }
                                Err(e) => self.error = Some(e),
                            }
                        }
                    });
                    for (combo, desc) in HOTKEY_PRESETS {
                        let label = format!("{combo}  ({})", tr(desc));
                        if q.is_empty() || label.to_lowercase().contains(&q) {
                            if chip(ui, &label, false, ui.available_width()).clicked() {
                                if let Ok((mods, key)) = buttons::parse_hotkey(combo) {
                                    self.send(Cmd::ButtonSet(
                                        slot,
                                        ButtonBinding::Keyboard { mods, key },
                                    ));
                                }
                            }
                        }
                    }
                }
                BtnCat::Keyboard => {
                    let kw = share(ui, 4);
                    let keys: Vec<(&str, u8)> = HID_KEYS
                        .iter()
                        .copied()
                        .filter(|(k, _)| q.is_empty() || k.to_lowercase().contains(&q))
                        .collect();
                    egui::Grid::new("hid_keys")
                        .spacing(Vec2::new(GAP, GAP))
                        .show(ui, |ui| {
                            for (i, (k, code)) in keys.iter().enumerate() {
                                if chip(ui, k, false, kw).clicked() {
                                    self.send(Cmd::ButtonSet(
                                        slot,
                                        ButtonBinding::Keyboard {
                                            mods: 0,
                                            key: *code,
                                        },
                                    ));
                                }
                                if i % 4 == 3 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                BtnCat::Macros => {
                    let macros = self.state.local_macros.clone();
                    if macros.is_empty() {
                        ui.label(RichText::new(tr("No saved macros yet.")).color(muted()).size(12.0));
                    }
                    for mac in macros {
                        if !q.is_empty() && !mac.name.to_lowercase().contains(&q) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} ({}, {})",
                                    mac.name,
                                    mac.mode,
                                    mac.steps.len()
                                ))
                                .color(ink())
                                .size(12.5),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if chip(ui, "Delete", false, 56.0).clicked() {
                                        self.send(Cmd::MacroDelete(mac.name.clone()));
                                    }
                                    if chip(ui, "Bind", false, 52.0).clicked() {
                                        self.send(Cmd::MacroBind(slot, mac.name.clone()));
                                    }
                                },
                            );
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("Create / Edit macro")).color(muted()).size(11.5));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.macro_name)
                            .hint_text(tr("Macro name"))
                            .desired_width(f32::INFINITY),
                    );
                    let mw = share(ui, 3);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        if chip(ui, "Once", self.macro_mode == MacroMode::Once, mw).clicked() {
                            self.macro_mode = MacroMode::Once;
                        }
                        if chip(ui, "Hold", self.macro_mode == MacroMode::Hold, mw).clicked() {
                            self.macro_mode = MacroMode::Hold;
                        }
                        if chip(ui, "Toggle", self.macro_mode == MacroMode::Toggle, mw).clicked() {
                            self.macro_mode = MacroMode::Toggle;
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.macro_steps_text)
                            .hint_text("tap:F delay:50 tap:G")
                            .desired_width(f32::INFINITY),
                    );
                    ui.label(
                        RichText::new(tr(
                            "Tokens: down:KEY up:KEY tap:KEY mdown:left mup:left scroll:up|down delay:MS",
                        ))
                            .color(muted())
                            .size(10.5),
                    );
                    if chip(ui, "Save macro", false, ui.available_width()).clicked() {
                        let name = self.macro_name.trim().to_string();
                        if name.is_empty() {
                            self.error = Some("Enter a macro name".into());
                        } else {
                            let parsed: Result<Vec<MacroStep>, String> = self
                                .macro_steps_text
                                .split_whitespace()
                                .try_fold(Vec::new(), |mut acc, tok| {
                                    acc.extend(MacroStep::parse_cli(tok)?);
                                    Ok(acc)
                                });
                            match parsed {
                                Ok(steps) if !steps.is_empty() => {
                                    self.send(Cmd::MacroSave(Macro {
                                        name,
                                        mode: self.macro_mode,
                                        steps,
                                    }));
                                }
                                Ok(_) => self.error = Some("Add at least one macro step".into()),
                                Err(e) => self.error = Some(e),
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.macro_file_path)
                                .hint_text("/path/to/macro.json")
                                .desired_width((ui.available_width() - 140.0).max(120.0)),
                        );
                        if chip(ui, "Import", false, 60.0).clicked()
                            && !self.macro_file_path.trim().is_empty()
                        {
                            self.send(Cmd::MacroImport(PathBuf::from(
                                self.macro_file_path.trim(),
                            )));
                        }
                        if chip(ui, "Export", false, 60.0).clicked()
                            && !self.macro_name.trim().is_empty()
                            && !self.macro_file_path.trim().is_empty()
                        {
                            self.send(Cmd::MacroExport(
                                self.macro_name.trim().to_string(),
                                PathBuf::from(self.macro_file_path.trim()),
                            ));
                        }
                    });
                }
            }
        });
    }

    // ------------------------------------------------------------- Tab: DPI

    fn dpi_tab(&mut self, ui: &mut egui::Ui) {
        let is_l7 = self.state.family == Family::L7;
        if is_l7 {
            section(ui, "Stages enabled");
            card(ui, |ui| {
                let w = share(ui, DPI_STAGES);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for n in 1..=DPI_STAGES as u8 {
                        if chip(ui, &n.to_string(), self.state.enabled_stages == n, w).clicked()
                            && self.state.enabled_stages != n
                        {
                            self.send(Cmd::DpiCount(n));
                        }
                    }
                });
                if self.state.supports_xy {
                    ui.add_space(6.0);
                    let mut split = self.local_split_xy;
                    row(ui, "Independent X / Y DPI", |ui| dot(ui, &mut split));
                    if split != self.local_split_xy {
                        self.local_split_xy = split;
                        self.send(Cmd::DpiSplitToggle(split));
                    }
                }
            });
            ui.add_space(8.0);
        }

        section(ui, "DPI");
        card(ui, |ui| {
            let count = (self.state.enabled_stages as usize).clamp(1, DPI_STAGES);
            let width = share(ui, count);
            let mut pick = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for s in 0..count {
                    let active = self.state.stage as usize == s;
                    if chip(ui, &self.state.dpi[s].to_string(), active, width).clicked() && !active
                    {
                        pick = Some(s as u8);
                    }
                }
            });
            if let Some(s) = pick {
                self.send(Cmd::Stage(s));
            }
            ui.add_space(14.0);

            let stage = (self.state.stage as usize).min(DPI_STAGES - 1);
            let mut x_val = self.state.dpi[stage];
            let range = self.state.dpi_min..=self.state.dpi_max;
            let split = self.local_split_xy && self.state.supports_xy;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if split { "X" } else { "DPI" })
                        .color(muted())
                        .size(12.0),
                );
                if EditableSlider::new("dpi_x", &mut x_val, range.clone())
                    .step(50.0)
                    .logarithmic(true)
                    .suffix(" dpi")
                    .readout_width(76.0)
                    .show(ui)
                {
                    let y = if split {
                        self.state.dpi_y[stage]
                    } else {
                        x_val
                    };
                    self.send(Cmd::DpiXy { stage, x: x_val, y });
                }
            });

            if split {
                let mut y_val = self.state.dpi_y[stage];
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Y").color(muted()).size(12.0));
                    if EditableSlider::new("dpi_y", &mut y_val, range)
                        .step(50.0)
                        .logarithmic(true)
                        .suffix(" dpi")
                        .readout_width(76.0)
                        .show(ui)
                    {
                        self.send(Cmd::DpiXy {
                            stage,
                            x: self.state.dpi[stage],
                            y: y_val,
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{x_val} / {y_val}"))
                            .color(hot())
                            .size(30.0),
                    );
                    ui.label(RichText::new(tr("dpi (X / Y)")).color(muted()).size(12.0));
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{x_val}")).color(hot()).size(38.0));
                    ui.add_space(2.0);
                    ui.label(RichText::new(tr("dpi")).color(muted()).size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("stage {stage}")).color(muted()).size(12.0));
                    });
                });
            }

            if is_l7 {
                ui.add_space(8.0);
                if chip(ui, "Restore DPI defaults", false, ui.available_width()).clicked() {
                    self.local_split_xy = false;
                    self.send(Cmd::DpiReset);
                }
            }
        });
    }

    // -------------------------------------------------------- Tab: Lighting

    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        if let Some(mut d) = self.dock_draft.clone() {
            section(ui, &format!("{} (FW {})", tr("MCHOSE MagDock"), d.firmware));
            card(ui, |ui| {
                ui.push_id("magdock", |ui| {
                let mut changed = false;
                let mut enabled = d.enabled;
                row(ui, "Lighting", |ui| dot(ui, &mut enabled));
                if enabled != d.enabled {
                    d.enabled = enabled;
                    changed = true;
                }

                ui.add_space(4.0);
                let mw = share(ui, DockMode::ALL.len());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for m in DockMode::ALL {
                        if chip(ui, m.label(), d.mode == m, mw).clicked() && d.mode != m {
                            d.mode = m;
                            d.enabled = true;
                            changed = true;
                        }
                    }
                });

                ui.add_space(6.0);
                let mut b = d.brightness;
                if slider_row(ui, "Brightness", &mut b, 1..=5, "/5") {
                    d.brightness = b;
                    d.enabled = true;
                    changed = true;
                }

                if d.mode.uses_speed() {
                    let mut sp = d.speed;
                    if slider_row(ui, "Speed", &mut sp, 1..=5, "/5") {
                        d.speed = sp;
                        changed = true;
                    }
                }

                if d.mode.uses_direction() {
                    row(ui, "Direction", |ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        if chip(ui, "CCW", d.direction == DockDirection::CounterClockwise, 60.0)
                            .clicked()
                        {
                            d.direction = DockDirection::CounterClockwise;
                            changed = true;
                        }
                        if chip(ui, "CW", d.direction == DockDirection::Clockwise, 60.0).clicked() {
                            d.direction = DockDirection::Clockwise;
                            changed = true;
                        }
                    });
                }

                if d.mode.uses_color() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("Color")).color(ink()).size(13.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for sw in DOCK_PALETTE {
                            let c32 = Color32::from_rgb(sw[0], sw[1], sw[2]);
                            let selected = d.color == sw;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(28.0, 28.0), egui::Sense::click());
                            ui.painter().circle_filled(rect.center(), 10.0, c32);
                            if selected {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    13.0,
                                    Stroke::new(2.0, ink()),
                                );
                            }
                            if resp.clicked() {
                                d.color = sw;
                                d.enabled = true;
                                changed = true;
                            }
                        }
                        let mut rgb = d.color;
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            d.color = rgb;
                            d.enabled = true;
                            changed = true;
                        }
                    });
                }

                ui.add_space(8.0);
                let bw = share(ui, 2);
                let mut action: Option<Cmd> = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    if chip(ui, "Sync to battery", false, bw).clicked() {
                        action = Some(Cmd::DockSyncBattery);
                    }
                    if chip(ui, "Reset dock lighting", false, bw).clicked() {
                        action = Some(Cmd::DockReset);
                    }
                });
                if let Some(cmd) = action {
                    self.send(cmd);
                } else if changed {
                    self.dock_draft = Some(d.clone());
                    self.send(Cmd::DockWrite(d));
                }
                });
            });
            ui.add_space(8.0);
        }

        if let Some(mut l) = self.state.mouse_light.clone() {
            section(ui, "Wired dock RGB");
            card(ui, |ui| {
                ui.push_id("wired_dock", |ui| {
                let mut changed = false;
                let mut enabled = l.enable;
                row(ui, "Lighting", |ui| dot(ui, &mut enabled));
                if enabled != l.enable {
                    l.enable = enabled;
                    changed = true;
                }
                let mw = share(ui, 4);
                egui::Grid::new("ml_modes")
                    .spacing(Vec2::new(GAP, GAP))
                    .show(ui, |ui| {
                        for (i, (id, name)) in dock::MOUSE_LIGHT_MODES.iter().enumerate() {
                            if chip(ui, name, l.id == *id, mw).clicked() && l.id != *id {
                                l.id = *id;
                                l.enable = true;
                                changed = true;
                            }
                            if i == 3 {
                                ui.end_row();
                            }
                        }
                    });
                let mut b = l.brightness;
                if slider_row(ui, "Brightness", &mut b, 0..=100, "%") {
                    l.brightness = b;
                    l.enable = b > 0;
                    changed = true;
                }
                if matches!(l.id, 3 | 5) {
                    let mut sp = l.speed;
                    if slider_row(ui, "Speed", &mut sp, 0..=2, "/2") {
                        l.speed = sp;
                        changed = true;
                    }
                }
                if l.id == 7 {
                    row(ui, "Direction", |ui| {
                        if chip(ui, "CCW", l.direction == 1, 60.0).clicked() {
                            l.direction = 1;
                            changed = true;
                        }
                        if chip(ui, "CW", l.direction == 0, 60.0).clicked() {
                            l.direction = 0;
                            changed = true;
                        }
                    });
                }
                let mut rgb = l.color;
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    l.color = rgb;
                    l.color2 = rgb;
                    l.enable = true;
                    changed = true;
                }
                if changed {
                    self.send(Cmd::MouseLightWrite(l));
                }
                });
            });
        }
    }

    // ----------------------------------------------------- Tab: Performance

    fn performance_tab(&mut self, ui: &mut egui::Ui) {
        self.presets(ui);
        ui.add_space(10.0);

        let is_g3 = self.state.family == Family::G3;
        if !is_g3 {
            section(ui, "Performance mode");
            card(ui, |ui| {
                let modes: &[(u8, &str)] = if self.state.max_game_mode < 3 {
                    &[(1, "Performance"), (2, "Esports")]
                } else {
                    &[(1, "Performance"), (2, "Esports"), (3, "Extreme")]
                };
                let mw = share(ui, modes.len());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for &(m, label) in modes {
                        if chip(ui, label, self.state.game_mode == m, mw).clicked()
                            && self.state.game_mode != m
                        {
                            self.send(Cmd::GameMode(m));
                        }
                    }
                });
            });
            ui.add_space(10.0);
        }

        self.rate_section(ui);
        ui.add_space(10.0);

        section(ui, "Sensor");
        card(ui, |ui| {
            let mut lod = self.state.lod;
            let labels = self.state.lod_labels;
            let lod_width = if labels.len() > 3 { 48.0 } else { 58.0 };
            let lod_row_label = if labels.len() > 3 {
                "Lift-off (mm)"
            } else {
                "Lift-off"
            };
            row(ui, lod_row_label, |ui| {
                ui.spacing_mut().item_spacing.x = if labels.len() > 3 { 5.0 } else { GAP };
                for (i, label) in labels.iter().enumerate().rev() {
                    let text = if labels.len() > 3 {
                        label.trim_end_matches(" mm")
                    } else {
                        *label
                    };
                    if chip(ui, text, lod as usize == i, lod_width).clicked() {
                        lod = i as u8;
                    }
                }
            });

            let mut motion = self.state.motion_sync;
            let mut ripple = self.state.ripple;
            let mut snap = self.state.angle_snap;
            if !is_g3 {
                row(ui, "Motion sync", |ui| dot(ui, &mut motion));
                row(ui, "Ripple control", |ui| dot(ui, &mut ripple));
            }
            row(ui, "Angle snapping", |ui| dot(ui, &mut snap));
            if lod != self.state.lod
                || motion != self.state.motion_sync
                || ripple != self.state.ripple
                || snap != self.state.angle_snap
            {
                self.send(Cmd::Flags {
                    lod_index: lod,
                    ripple,
                    angle_snap: snap,
                    motion_sync: motion,
                });
            }

            if self.state.family == Family::L7 {
                let mut deg = self.state.rotate_deg;
                row(ui, "Sensor rotation", |ui| {
                    if chip(ui, "0°", deg == 0, 36.0).clicked() && self.state.rotate_deg != 0 {
                        self.send(Cmd::Rotate(0));
                    }
                    if EditableSlider::new("sensor_rotation", &mut deg, -30..=30i8)
                        .trailing_fill(false)
                        .suffix("°")
                        .readout_width(48.0)
                        .show(ui)
                    {
                        self.send(Cmd::Rotate(deg));
                    }
                });
            }
        });

        ui.add_space(10.0);
        section(ui, "Buttons and power");
        card(ui, |ui| {
            let mut debounce = self.state.debounce;
            if slider_row(ui, "Debounce", &mut debounce, 0..=30, " ms") {
                self.send(Cmd::Debounce(debounce));
            }

            let mut sleep = self.state.sleep;
            let sleep_range = if self.state.family == Family::V3 { 0..=60 } else { 0..=100 };
            if slider_row_with(
                ui,
                "Sleep",
                EditableSlider::new("sleep", &mut sleep, sleep_range)
                    .suffix(" min")
                    .zero_text(&tr("off"))
                    .readout_width(58.0),
            ) {
                self.send(Cmd::Sleep(sleep));
            }
        });
    }

    fn presets(&mut self, ui: &mut egui::Ui) {
        let names: Vec<String> = preset::all().into_keys().collect();
        if names.is_empty() {
            return;
        }
        section(ui, "Preset");
        card(ui, |ui| {
            let width = share(ui, names.len());
            let mut pick = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for name in &names {
                    let active = self.state.preset.as_ref() == Some(name);
                    if chip(ui, name, active, width).clicked() && !active {
                        pick = Some(name.clone());
                    }
                }
            });
            if let Some(name) = pick {
                self.send(Cmd::Preset(name));
            }
        });
    }

    fn rate_section(&mut self, ui: &mut egui::Ui) {
        let rates = self.state.rates;
        section(ui, "Report rate");
        card(ui, |ui| {
            let width = share(ui, rates.len());
            let mut pick = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for (i, hz) in rates.iter().enumerate() {
                    let active = self.state.rate as usize == i;
                    if chip(ui, &format!("{hz}"), active, width).clicked() && !active {
                        pick = Some(i as u8);
                    }
                }
            });
            if let Some(i) = pick {
                self.send(Cmd::Rate(i));
            }
        });
    }

    // ----------------------------------------------------------- Tab: Other

    fn other_tab(&mut self, ui: &mut egui::Ui) {
        section(ui, "System");
        card(ui, |ui| {
            let mut on = self.autostart;
            let start_label = if cfg!(windows) {
                "Start with Windows"
            } else {
                "Start at login"
            };
            let response = ui.checkbox(&mut on, tr(start_label));
            ui.label(
                RichText::new(tr(
                    "Registers this program to start hidden in the tray when you sign in.",
                ))
                .color(muted())
                .size(11.5),
            );
            if response.changed() {
                match set_autostart(on) {
                    Ok(()) => {
                        self.autostart = on;
                        self.error = None;
                        self.status = Some(if on {
                            tr("Will start with Windows")
                        } else {
                            tr("Removed from Windows startup")
                        });
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if !self.tray_enabled {
                ui.label(
                    RichText::new(tr("Tray is off for this run. Closing the window quits."))
                        .color(muted())
                        .size(11.5),
                );
            }
        });
        ui.add_space(10.0);

        section(ui, "Device & firmware");
        card(ui, |ui| {
            ui.label(RichText::new(&self.state.model).color(ink()).size(13.5));
            ui.label(RichText::new(&self.state.usb_id).color(muted()).size(11.5));
            ui.label(
                RichText::new(format!("{}: {}", tr("Mouse FW"), self.state.firmware))
                    .color(muted())
                    .size(12.0),
            );
            if !self.state.receiver_fw.is_empty() {
                ui.label(
                    RichText::new(format!("{}: {}", tr("Receiver FW"), self.state.receiver_fw))
                        .color(muted())
                        .size(12.0),
                );
            }
            if let Some(d) = &self.state.dock {
                ui.label(
                    RichText::new(format!("{}: {}", tr("MagDock FW"), d.firmware))
                        .color(muted())
                        .size(12.0),
                );
            }
        });

        if self.state.family == Family::L7 {
            ui.add_space(10.0);
            section(ui, "Onboard profile names");
            card(ui, |ui| {
                for i in 0..ONBOARD_SLOTS {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} {}", tr("Slot"), i + 1))
                                .color(muted())
                                .size(12.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.rename_buf[i])
                                .desired_width((ui.available_width() - 80.0).max(120.0)),
                        );
                        if chip(ui, "Rename", false, 68.0).clicked() {
                            self.send(Cmd::ProfileRename(i as u8, self.rename_buf[i].clone()));
                        }
                    });
                }
            });

            ui.add_space(10.0);
            section(ui, "Local custom profiles");
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_profile_name)
                            .hint_text(tr("Profile name"))
                            .desired_width((ui.available_width() - 120.0).max(120.0)),
                    );
                    if chip(ui, "Save current", false, 108.0).clicked()
                        && !self.new_profile_name.trim().is_empty()
                    {
                        self.send(Cmd::ProfileSaveLocal(
                            self.new_profile_name.trim().to_string(),
                        ));
                    }
                });
                let profiles = self.state.local_profiles.clone();
                if profiles.is_empty() {
                    ui.label(RichText::new(tr("No local profiles saved.")).color(muted()).size(12.0));
                }
                let active_slot = self.state.profile_index;
                for p in profiles {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&p.name).color(ink()).size(13.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if chip(ui, "Delete", false, 56.0).clicked() {
                                self.send(Cmd::ProfileDeleteLocal(p.name.clone()));
                            }
                            if chip(ui, "Apply", false, 52.0).clicked() {
                                self.send(Cmd::ProfileApplyLocal(p.name.clone(), active_slot));
                            }
                        });
                    });
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile_file_path)
                            .hint_text("/path/to/profile.json")
                            .desired_width((ui.available_width() - 140.0).max(120.0)),
                    );
                    if chip(ui, "Import", false, 60.0).clicked()
                        && !self.profile_file_path.trim().is_empty()
                    {
                        self.send(Cmd::ProfileImport(PathBuf::from(
                            self.profile_file_path.trim(),
                        )));
                    }
                    if chip(ui, "Export", false, 60.0).clicked()
                        && !self.new_profile_name.trim().is_empty()
                        && !self.profile_file_path.trim().is_empty()
                    {
                        self.send(Cmd::ProfileExport(
                            self.new_profile_name.trim().to_string(),
                            PathBuf::from(self.profile_file_path.trim()),
                        ));
                    }
                });
            });

            ui.add_space(10.0);
            section(ui, "Backup & factory reset");
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.backup_path)
                            .hint_text("/path/to/config.bin")
                            .desired_width((ui.available_width() - 140.0).max(120.0)),
                    );
                    if chip(ui, "Backup", false, 60.0).clicked()
                        && !self.backup_path.trim().is_empty()
                    {
                        self.send(Cmd::Backup(PathBuf::from(self.backup_path.trim())));
                    }
                    if chip(ui, "Restore", false, 62.0).clicked()
                        && !self.backup_path.trim().is_empty()
                    {
                        self.send(Cmd::Restore(PathBuf::from(self.backup_path.trim())));
                    }
                });
                ui.add_space(6.0);
                if self.confirm_factory_reset {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr("Reset active onboard profile?"))
                                .color(bad())
                                .size(12.5),
                        );
                        if chip(ui, "Confirm", true, 72.0).clicked() {
                            self.confirm_factory_reset = false;
                            self.send(Cmd::FactoryReset);
                        }
                        if chip(ui, "Cancel", false, 62.0).clicked() {
                            self.confirm_factory_reset = false;
                        }
                    });
                } else if chip(ui, "Factory reset active profile", false, ui.available_width())
                    .clicked()
                {
                    self.confirm_factory_reset = true;
                }
            });
        }
    }
}

// ----------------------------------------------------------------- widgets

const GAP: f32 = 8.0;

fn share(ui: &egui::Ui, n: usize) -> f32 {
    ((ui.available_width() - GAP * (n.max(1) as f32 - 1.0)) / n.max(1) as f32).max(34.0)
}

fn binding_text(binding: &ButtonBinding, slot: ButtonSlot) -> String {
    match binding {
        ButtonBinding::Macro(name) if name.is_empty() => tr("Macro"),
        ButtonBinding::Macro(name) => format!("{}: {name}", tr("Macro")),
        other => tr(&other.label_for(slot)),
    }
}

fn action_matches(label: &str, query: &str) -> bool {
    let q = query.to_lowercase();
    label.to_lowercase().contains(&q) || tr(label).to_lowercase().contains(&q)
}

fn section(ui: &mut egui::Ui, title: &str) {
    let title = tr(title);
    let cjk = title.chars().any(|c| c as u32 > 0x2E80);
    let shown = if cjk {
        title
    } else {
        let spaced: String = title
            .to_uppercase()
            .chars()
            .flat_map(|c| [c, ' '])
            .collect();
        spaced.trim_end().to_string()
    };
    ui.label(RichText::new(shown).color(muted()).size(9.5));
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new()
        .fill(card_bg())
        .stroke(Stroke::new(1.0, line()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn chip(ui: &mut egui::Ui, label: &str, active: bool, width: f32) -> egui::Response {
    let label = tr(label);
    let text_w = label.chars().count() as f32 * 7.1 + 22.0;
    let width = width.max(text_w).min(ui.available_width().max(34.0));
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let text = RichText::new(label)
        .color(if active { on_accent() } else { ink() })
        .size(12.5);
    ui.add_sized(
        Vec2::new(width, 30.0),
        egui::Button::new(text)
            .fill(if active {
                accent()
            } else if hovered {
                line()
            } else {
                chip_fill()
            })
            .stroke(if active {
                Stroke::NONE
            } else {
                Stroke::new(1.0, line())
            })
            .corner_radius(CornerRadius::same(10)),
    )
}

fn dot(ui: &mut egui::Ui, value: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
    }
    let painter = ui.painter();
    let centre = rect.center();
    if *value {
        painter.circle_filled(centre, 7.0, accent());
    } else {
        painter.circle_stroke(centre, 7.0, Stroke::new(1.5, line()));
    }
    response.clicked()
}

fn slider_row<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    suffix: &str,
) -> bool {
    slider_row_with(ui, label, EditableSlider::new(label, value, range).suffix(suffix))
}

fn slider_row_with<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    slider: EditableSlider<'_, T>,
) -> bool {
    row(ui, label, |ui| slider.show(ui))
}

fn row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(RichText::new(tr(label)).color(ink()).size(13.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            out = Some(add(ui));
        });
    });
    out.unwrap()
}

// -------------------------------------------------------------------- main

pub fn run(args: Vec<String>) -> eframe::Result {
    migrate_autostart();
    let launch = Launch {
        tray: !args.iter().any(|a| a == "--no-tray"),
        start_hidden: args.iter().any(|a| a == "--start-hidden"),
    };
    let icon = egui::IconData {
        rgba: WINDOW_ICON_RGBA.to_vec(),
        width: WINDOW_ICON_W,
        height: WINDOW_ICON_H,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 820.0])
            .with_min_inner_size([460.0, 520.0])
            .with_title("mchose")
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "mchose",
        options,
        Box::new(move |cc| {
            load_appearance();
            install_font(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            cc.egui_ctx.all_styles_mut(|s| {
                s.spacing.slider_width = 190.0;
                s.spacing.interact_size.y = 26.0;
                s.spacing.scroll.bar_width = 4.0;
                s.spacing.scroll.floating = true;
            });
            Ok(Box::new(App::new(&cc.egui_ctx, launch)))
        }),
    )
}

struct Launch {
    tray: bool,
    start_hidden: bool,
}

enum TrayAction {
    Show,
    Quit,
    Profile(u8),
}

fn install_tray(ctx: egui::Context) -> Result<(tray_icon::TrayIcon, Receiver<TrayAction>), String> {
    let (tx, rx) = channel();
    let ctx_menu = ctx.clone();
    let tx_menu = tx.clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
        let id = event.id.as_ref();
        let action = if id == "show" {
            Some(TrayAction::Show)
        } else if id == "quit" {
            Some(TrayAction::Quit)
        } else if let Some(slot) = id.strip_prefix("profile-") {
            slot.parse().ok().map(TrayAction::Profile)
        } else {
            None
        };
        if let Some(action) = action {
            let _ = tx_menu.send(action);
            ctx_menu.request_repaint();
        }
    }));
    let ctx_click = ctx;
    let tx_click = tx;
    tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
        let show = match event {
            tray_icon::TrayIconEvent::Click {
                button,
                button_state,
                ..
            } => {
                button == tray_icon::MouseButton::Left
                    && button_state == tray_icon::MouseButtonState::Up
            }
            tray_icon::TrayIconEvent::DoubleClick { button, .. } => {
                button == tray_icon::MouseButton::Left
            }
            _ => false,
        };
        if show {
            let _ = tx_click.send(TrayAction::Show);
            ctx_click.request_repaint();
        }
    }));

    let icon = tray_icon::Icon::from_rgba(TRAY_ICON_RGBA.to_vec(), TRAY_ICON_W, TRAY_ICON_H)
        .map_err(|e| format!("tray icon: {e}"))?;
    let tray = tray_icon::TrayIconBuilder::new()
        .with_tooltip("mchose-rs")
        .with_icon(icon)
        .with_menu(Box::new(tray_menu(&Snapshot::default())))
        .build()
        .map_err(|e| format!("tray icon: {e}"))?;
    Ok((tray, rx))
}

fn tray_menu(state: &Snapshot) -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id("show", tr("Show"), true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let profiles_ok = state.present && state.family != Family::G3;
    for i in 0..ONBOARD_SLOTS {
        let name = if state.profile_names[i].is_empty() {
            format!("{} {}", tr("Profile"), i + 1)
        } else {
            state.profile_names[i].clone()
        };
        let mark = if state.present && state.profile_index == i as u8 {
            "● "
        } else {
            ""
        };
        let _ = menu.append(&MenuItem::with_id(
            format!("profile-{i}"),
            format!("{mark}{name}"),
            profiles_ok,
            None,
        ));
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let battery = if state.present {
        i18n::fill(
            "Battery: {0}",
            &[&format!(
                "{}%{}",
                state.battery,
                if state.charging {
                    format!(" {}", tr("charging"))
                } else {
                    String::new()
                }
            )],
        )
    } else {
        tr("Battery: —")
    };
    let _ = menu.append(&MenuItem::with_id("battery", battery, false, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", tr("Quit"), true, None));
    menu
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_VALUE: &str = "mchose-rs";

fn autostart_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    Ok(format!("\"{}\" --start-hidden", exe.display()))
}

fn install_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut chain = Vec::new();
    if let Some(ui) = read_font(&[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ]) {
        fonts.font_data.insert(
            "ui".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(ui)),
        );
        chain.push("ui".to_owned());
    }
    // Always, not only in Chinese. Profile names and the 中文 label are CJK
    // even when the UI language is English. egui cannot parse a TTC, so a
    // collection is unpacked to one face before it is installed.
    if let Some(cjk) = load_cjk() {
        fonts
            .font_data
            .insert("cjk".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(cjk)));
        chain.push("cjk".to_owned());
    }
    if chain.is_empty() {
        return;
    }
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.insert(family, chain.clone());
    }
    ctx.set_fonts(fonts);
}

fn read_font(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| {
        let bytes = std::fs::read(path).ok()?;
        if bytes.is_empty() { None } else { Some(bytes) }
    })
}

fn load_cjk() -> Option<Vec<u8>> {
    const PATHS: &[&str] = &[
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        r"C:\Windows\Fonts\malgun.ttf",
        r"C:\Windows\Fonts\msgothic.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansSC-Regular.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
    ];
    PATHS.iter().find_map(|path| font_file(path))
}

fn font_file(path: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(b"ttcf") {
        return extract_sfnt(&bytes, 0);
    }
    if bytes.len() > 12 { Some(bytes) } else { None }
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Pull one face out of a TrueType collection. egui parses a single sfnt only;
/// handing it the TTC makes every CJK glyph draw as `?`.
fn extract_sfnt(data: &[u8], index: u32) -> Option<Vec<u8>> {
    if data.len() < 12 || &data[..4] != b"ttcf" {
        return None;
    }
    let count = be32(data, 8)?;
    if index >= count {
        return None;
    }
    let face = be32(data, 12 + index as usize * 4)? as usize;
    if face.checked_add(12)? > data.len() {
        return None;
    }
    let tables = be16(data, face + 4)? as usize;
    if tables == 0 || tables > 64 {
        return None;
    }
    let dir = face + 12;
    if dir.checked_add(tables * 16)? > data.len() {
        return None;
    }
    let mut records = Vec::with_capacity(tables);
    for i in 0..tables {
        let rec = dir + i * 16;
        let tag = data.get(rec..rec + 4)?.to_vec();
        let sum = be32(data, rec + 4)?;
        let off = be32(data, rec + 8)? as usize;
        let len = be32(data, rec + 12)? as usize;
        if off.checked_add(len)? > data.len() || len > 32 * 1024 * 1024 {
            return None;
        }
        records.push((tag, sum, off, len));
    }
    let mut cursor = 12 + tables * 16;
    let mut placed = Vec::with_capacity(tables);
    for (tag, sum, off, len) in &records {
        cursor = (cursor + 3) & !3;
        placed.push((tag.clone(), *sum, cursor, *off, *len));
        cursor = cursor.checked_add(*len)?;
    }
    let mut out = vec![0u8; cursor];
    out[..12].copy_from_slice(&data[face..face + 12]);
    for (i, (tag, sum, new_off, old_off, len)) in placed.iter().enumerate() {
        let rec = 12 + i * 16;
        out[rec..rec + 4].copy_from_slice(tag);
        out[rec + 4..rec + 8].copy_from_slice(&sum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&(*new_off as u32).to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&(*len as u32).to_be_bytes());
        out[*new_off..*new_off + *len].copy_from_slice(&data[*old_off..*old_off + *len]);
    }
    Some(out)
}

#[cfg(test)]
mod font_extract {
    use super::extract_sfnt;

    #[test]
    fn yahei_is_one_face() {
        let path = r"C:\Windows\Fonts\msyh.ttc";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let raw = std::fs::read(path).unwrap();
        let face = extract_sfnt(&raw, 0).expect("face");
        assert!(
            face.starts_with(&[0, 1, 0, 0]) || face.starts_with(b"OTTO") || face.starts_with(b"true")
        );
        assert!(face.windows(4).any(|w| w == b"cmap"));
        assert!(face.len() > 100_000 && face.len() < raw.len());
    }
}

fn appearance_path() -> std::path::PathBuf {
    mchose::app_dir().join("ui.conf")
}

fn load_appearance() {
    let text = std::fs::read_to_string(appearance_path()).unwrap_or_default();
    let mut light = false;
    let mut lang = i18n::system_lang();
    let mut saw_lang = false;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("light=") {
            light = v != "0";
        }
        if let Some(v) = line.strip_prefix("lang=") {
            if let Some(parsed) = i18n::Lang::from_code(v.trim()) {
                lang = parsed;
                saw_lang = true;
            }
        }
    }
    if !saw_lang {
        lang = i18n::system_lang();
    }
    theme::set_light(light);
    i18n::set_lang(lang);
}

fn save_appearance() {
    let path = appearance_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        path,
        format!(
            "light={}\nlang={}\n",
            u8::from(theme::is_light()),
            i18n::lang().code()
        ),
    );
}

fn migrate_autostart() {
    #[cfg(windows)]
    {
        let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let Ok(key) = hkcu.open_subkey_with_flags(
            RUN_KEY,
            winreg::enums::KEY_READ | winreg::enums::KEY_SET_VALUE,
        ) else {
            return;
        };
        let Ok(value) = key.get_value::<String, _>(RUN_VALUE) else {
            return;
        };
        if value.to_ascii_lowercase().contains("mchose-gui") {
            if let Ok(cmd) = autostart_command() {
                let _ = key.set_value(RUN_VALUE, &cmd);
            }
        }
    }
}

fn autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY, winreg::enums::KEY_READ) else {
            return false;
        };
        return matches!(key.get_value::<String, _>(RUN_VALUE), Ok(v) if !v.is_empty());
    }
    #[cfg(not(windows))]
    {
        login_path().is_file()
    }
}

fn set_autostart(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(RUN_KEY, winreg::enums::KEY_SET_VALUE)
            .map_err(|e| format!("open Run key: {e}"))?;
        return if on {
            key.set_value(RUN_VALUE, &autostart_command()?)
                .map_err(|e| format!("write Run key: {e}"))
        } else {
            match key.delete_value(RUN_VALUE) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("remove Run key: {e}")),
            }
        };
    }
    #[cfg(not(windows))]
    {
        let path = login_path();
        if !on {
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("remove login item: {e}")),
            }
        } else if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("login folder: {e}"))?;
            std::fs::write(&path, login_file(&autostart_command()?))
                .map_err(|e| format!("write login item: {e}"))
        } else {
            Err("no home directory".into())
        }
    }
}

#[cfg(not(windows))]
fn login_path() -> std::path::PathBuf {
    let home = dirs::home_dir().unwrap_or_default();
    #[cfg(target_os = "macos")]
    {
        home.join("Library/LaunchAgents/rs.mchose.plist")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.join(".config/autostart/mchose.desktop")
    }
}

#[cfg(not(windows))]
fn login_file(command: &str) -> String {
    let exe = command.trim_matches('"').trim_end_matches(" --start-hidden");
    #[cfg(target_os = "macos")]
    {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>rs.mchose</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--start-hidden</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!(
            "[Desktop Entry]\nType=Application\nName=mchose\nExec={command}\nX-GNOME-Autostart-enabled=true\n"
        )
    }
}
