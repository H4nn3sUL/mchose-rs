//! Device worker. One command at a time, no UI types, no GPU.

use super::i18n::{self, tr};
use mchose::buttons::{self, ButtonBinding, ButtonSlot, Macro, BUTTON_COUNT};
use mchose::device::{Family, Mouse};
use mchose::dock::{self, DockState, MagDock};
use mchose::g3;
use mchose::hidraw::HidRaw;
use mchose::logln;
use mchose::preset::{self, Preset};
use mchose::profile::{self, LocalProfile, ONBOARD_SLOTS};
use mchose::proto::{self, Config, L7ModelSpec, MouseLight, DPI_STAGES};
use mchose::v3;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

const RATES: [u32; 6] = [125, 500, 1000, 2000, 4000, 8000];

#[derive(Clone)]
pub struct Snapshot {
    pub present: bool,
    pub family: Family,
    pub wired: bool,
    pub dpi_min: u16,
    pub dpi_max: u16,
    pub rates: &'static [u32],
    pub lod_labels: &'static [&'static str],
    pub model: String,
    pub usb_id: String,
    pub firmware: String,
    pub receiver_fw: String,
    pub link: String,
    pub online: bool,
    pub battery: u8,
    pub charging: bool,
    pub profile_index: u8,
    pub profile_names: [String; ONBOARD_SLOTS],
    pub dpi: [u16; DPI_STAGES],
    pub dpi_y: [u16; DPI_STAGES],
    pub enabled_stages: u8,
    pub split_xy: bool,
    pub supports_xy: bool,
    pub stage: u8,
    pub rate: u8,
    pub debounce: u8,
    pub sleep: u8,
    pub ripple: bool,
    pub angle_snap: bool,
    pub motion_sync: bool,
    pub lod: u8,
    pub game_mode: u8,
    pub max_game_mode: u8,
    pub rotate_deg: i8,
    pub buttons: [ButtonBinding; BUTTON_COUNT],
    pub preset: Option<String>,
    pub dock: Option<DockState>,
    pub mouse_light: Option<MouseLight>,
    pub local_profiles: Vec<LocalProfile>,
    pub local_macros: Vec<Macro>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            present: false,
            family: Family::L7,
            wired: false,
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
            buttons: std::array::from_fn(|_| ButtonBinding::Default),
            preset: None,
            dock: None,
            mouse_light: None,
            local_profiles: Vec::new(),
            local_macros: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub enum Cmd {
    Refresh,
    Preset(String),
    ProfileSwitch(u8),
    ProfileRename(u8, String),
    ProfileSaveLocal(String),
    ProfileApplyLocal(String, u8),
    ProfileDeleteLocal(String),
    ProfileExport(String, PathBuf),
    ProfileImport(PathBuf),
    DpiXy { stage: usize, x: u16, y: u16 },
    DpiCount(u8),
    DpiSplitToggle(bool),
    DpiReset,
    Stage(u8),
    Rate(u8),
    Debounce(u8),
    Sleep(u8),
    Flags { lod_index: u8, ripple: bool, angle_snap: bool, motion_sync: bool },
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

pub enum Msg {
    State(Box<Snapshot>, Option<String>),
    Error(String),
}

pub fn handle(cmd: Cmd) -> Msg {
    let mut status: Option<String> = None;
    let result = (|| -> Result<Snapshot, String> {
        if matches!(cmd, Cmd::DockWrite(_) | Cmd::DockReset | Cmd::DockSyncBattery) {
            return dock_cmd(&cmd, &mut status);
        }
        let m = open()?;
        match m.family {
            Family::L7 => apply_l7(&m, &cmd, &mut status),
            Family::G3 => apply_g3(&m, &cmd, &mut status),
            Family::V3 => apply_v3(&m, &cmd, &mut status),
        }
    })();
    match result {
        Ok(s) => Msg::State(Box::new(s), status),
        Err(e) => Msg::Error(e),
    }
}

fn dock_cmd(cmd: &Cmd, status: &mut Option<String>) -> Result<Snapshot, String> {
    let dock = MagDock::open().map_err(str_err)?;
    match cmd {
        Cmd::DockWrite(s) => {
            dock.write_state(s).map_err(str_err)?;
            *status = Some(tr("MagDock lighting updated"));
        }
        Cmd::DockReset => {
            dock.reset().map_err(str_err)?;
            *status = Some(tr("MagDock lighting reset"));
        }
        Cmd::DockSyncBattery => {
            let m = open()?;
            let snap = read_any(&m)?;
            if !snap.online {
                return Err(tr("mouse is offline; cannot sync MagDock to battery"));
            }
            let cur = dock.read_state().map_err(str_err)?;
            let target = dock::battery_dock_state(&cur, snap.battery, 10, None);
            dock.write_state(&target).map_err(str_err)?;
            *status = Some(i18n::fill(
                "MagDock synced to battery ({0}% -> {1} {2})",
                &[
                    &snap.battery.to_string(),
                    &target.mode.to_string(),
                    &dock::format_hex_color(target.color),
                ],
            ));
            return read_any(&m);
        }
        _ => {}
    }
    match open() {
        Ok(m) => read_any(&m),
        Err(_) => {
            let mut s = Snapshot::default();
            s.dock = dock.read_state().ok();
            Ok(s)
        }
    }
}

fn apply_l7(m: &Mouse, cmd: &Cmd, status: &mut Option<String>) -> Result<Snapshot, String> {
    let dev = &m.dev;
    let id = proto::identity(dev).map_err(str_err)?;
    let spec = proto::model_spec(id.pid, &m.name);
    let wired = id.connect_mode != 1;
    match cmd {
        Cmd::Refresh => {}
        Cmd::Preset(name) => {
            let p = preset::get(name).ok_or_else(|| format!("no preset {name:?}"))?;
            let fw = proto::version_string(dev).unwrap_or_default();
            preset::apply_with_max_game_mode(dev, &p, spec.max_game_mode(&fw)).map_err(str_err)?;
        }
        Cmd::ProfileSwitch(slot) => {
            proto::set_profile(dev, *slot).map_err(str_err)?;
            thread::sleep(Duration::from_millis(100));
        }
        Cmd::ProfileRename(slot, name) => {
            proto::write_profile_name(dev, *slot, name).map_err(str_err)?;
            *status = Some(i18n::fill("Profile {0} renamed", &[&(slot + 1).to_string()]));
        }
        Cmd::ProfileSaveLocal(name) => {
            let p = profile::capture_from_mouse(dev, spec, name).map_err(str_err)?;
            profile::save_profile(&p).map_err(str_err)?;
            *status = Some(i18n::fill("Saved profile {0}", &[name]));
        }
        Cmd::ProfileApplyLocal(name, slot) => {
            let p = profile::load_profile(name).map_err(str_err)?;
            profile::apply_to_onboard(dev, spec, *slot, &p).map_err(str_err)?;
            *status = Some(i18n::fill(
                "Loaded {0} into slot {1}",
                &[name, &(slot + 1).to_string()],
            ));
        }
        Cmd::ProfileDeleteLocal(name) => {
            profile::delete_profile(name).map_err(str_err)?;
            *status = Some(i18n::fill("Deleted profile {0}", &[name]));
        }
        Cmd::ProfileExport(name, path) => {
            let p = profile::load_profile(name).map_err(str_err)?;
            profile::export_file(&p, path).map_err(str_err)?;
            *status = Some(i18n::fill("Exported to {0}", &[&path.display().to_string()]));
        }
        Cmd::ProfileImport(path) => {
            let p = profile::import_file(path).map_err(str_err)?;
            profile::save_profile(&p).map_err(str_err)?;
            *status = Some(i18n::fill("Imported profile {0}", &[&p.name]));
        }
        Cmd::DpiXy { stage, x, y } => {
            if *stage >= DPI_STAGES {
                return Err(tr("DPI stage is out of range"));
            }
            let cur = Config::read(dev).map_err(str_err)?;
            let mut xs = cur.dpi_all();
            let mut ys = cur.dpi_y_all();
            xs[*stage] = (*x).clamp(proto::DPI_MIN, spec.dpi_max);
            ys[*stage] = (*y).clamp(proto::DPI_MIN, spec.dpi_max);
            let active = cur.link_dpi_stage(wired);
            if cur.supports_xy_dpi() {
                proto::set_dpi_xy(dev, active, cur.enabled_stages(), &xs, &ys).map_err(str_err)?;
            } else {
                edit_l7(dev, |c| c.set_dpi_xy(*stage, xs[*stage], ys[*stage]))?;
            }
        }
        Cmd::DpiCount(count) => {
            let cur = Config::read(dev).map_err(str_err)?;
            let c = (*count).clamp(1, DPI_STAGES as u8);
            let active = cur.link_dpi_stage(wired).min(c - 1);
            proto::set_dpi_xy(dev, active, c, &cur.dpi_all(), &cur.dpi_y_all()).map_err(str_err)?;
        }
        Cmd::DpiSplitToggle(enable) => {
            if !*enable {
                let cur = Config::read(dev).map_err(str_err)?;
                let xs = cur.dpi_all();
                proto::set_dpi_xy(dev, cur.link_dpi_stage(wired), cur.enabled_stages(), &xs, &xs)
                    .map_err(str_err)?;
            }
        }
        Cmd::DpiReset => {
            let d = spec.default_dpi;
            proto::set_dpi_xy(dev, 2, DPI_STAGES as u8, &d, &d).map_err(str_err)?;
            *status = Some(tr("DPI reset to defaults"));
        }
        Cmd::Stage(n) => edit_l7(dev, |c| c.set_link_dpi_stage(*n, wired))?,
        Cmd::Rate(index) => {
            let cur = Config::read(dev).map_err(str_err)?;
            if wired {
                proto::set_report_rate(dev, *index, cur.wireless_rate_index()).map_err(str_err)?;
            } else {
                proto::set_report_rate(dev, cur.wired_rate_index(), *index).map_err(str_err)?;
            }
        }
        Cmd::Debounce(ms) => {
            proto::set_debounce(dev, *ms).map_err(str_err)?;
        }
        Cmd::Sleep(min) => {
            proto::set_sleep(dev, *min).map_err(str_err)?;
        }
        Cmd::Flags { lod_index, ripple, angle_snap, motion_sync } => {
            let wire = spec.lod.index_to_wire(*lod_index);
            proto::set_sensor_settings(dev, wire, Some(*ripple), Some(*angle_snap), Some(*motion_sync), None, None)
                .map_err(str_err)?;
        }
        Cmd::GameMode(mode) => {
            let fw = proto::version_string(dev).unwrap_or_default();
            proto::set_game_mode(dev, spec.clamp_game_mode(&fw, *mode)).map_err(str_err)?;
        }
        Cmd::Rotate(deg) => {
            proto::set_rotation(dev, *deg).map_err(str_err)?;
        }
        Cmd::ButtonSet(slot, binding) => {
            buttons::set_button(dev, *slot, binding).map_err(str_err)?;
        }
        Cmd::ButtonResetAll => {
            proto::reset_buttons(dev).map_err(str_err)?;
            thread::sleep(Duration::from_millis(120));
            *status = Some(tr("Buttons restored to defaults"));
        }
        Cmd::MacroSave(mac) => {
            buttons::save_macro(mac).map_err(str_err)?;
            *status = Some(i18n::fill("Saved macro {0}", &[&mac.name]));
        }
        Cmd::MacroDelete(name) => {
            buttons::delete_macro(name).map_err(str_err)?;
            *status = Some(i18n::fill("Deleted macro {0}", &[name]));
        }
        Cmd::MacroBind(slot, name) => {
            let mac = buttons::load_macro(name).map_err(str_err)?;
            buttons::upload_macro(dev, *slot, &mac).map_err(str_err)?;
            *status = Some(i18n::fill("Bound {0} to {1}", &[name, &tr(slot.label())]));
        }
        Cmd::MacroExport(name, path) => {
            let mac = buttons::load_macro(name).map_err(str_err)?;
            buttons::export_macro(&mac, path).map_err(str_err)?;
            *status = Some(i18n::fill("Exported macro to {0}", &[&path.display().to_string()]));
        }
        Cmd::MacroImport(path) => {
            let mac = buttons::import_macro(path).map_err(str_err)?;
            buttons::save_macro(&mac).map_err(str_err)?;
            *status = Some(i18n::fill("Imported macro {0}", &[&mac.name]));
        }
        Cmd::MouseLightWrite(l) => proto::write_mouse_light(dev, l).map_err(str_err)?,
        Cmd::Backup(path) => {
            let c = Config::read(dev).map_err(str_err)?;
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            std::fs::write(path, c.body).map_err(str_err)?;
            *status = Some(i18n::fill("Backup saved to {0}", &[&path.display().to_string()]));
        }
        Cmd::Restore(path) => {
            let raw = std::fs::read(path).map_err(str_err)?;
            if raw.len() != 63 {
                return Err(i18n::fill("expected 63-byte config, got {0}", &[&raw.len().to_string()]));
            }
            let mut c = Config::read(dev).map_err(str_err)?;
            c.body.copy_from_slice(&raw);
            c.write(dev).map_err(str_err)?;
            proto::confirm(dev, &c).map_err(str_err)?;
            *status = Some(i18n::fill("Restored from {0}", &[&path.display().to_string()]));
        }
        Cmd::FactoryReset => {
            proto::factory_reset(dev).map_err(str_err)?;
            thread::sleep(Duration::from_millis(200));
            *status = Some(tr("Active onboard profile reset to factory defaults"));
        }
        Cmd::DockWrite(_) | Cmd::DockSyncBattery | Cmd::DockReset => {}
    }
    read_l7(m, &id, spec)
}

fn apply_g3(m: &Mouse, cmd: &Cmd, _status: &mut Option<String>) -> Result<Snapshot, String> {
    match cmd {
        Cmd::Refresh => {}
        Cmd::Preset(name) => {
            let p = preset::get(name).ok_or_else(|| format!("no preset {name:?}"))?;
            edit_g3(m, |c| c.apply_preset(&p))?;
        }
        Cmd::DpiXy { stage, x, .. } => {
            if *stage >= g3::DPI_STAGES {
                return Err(tr("DPI stage is out of range"));
            }
            edit_g3(m, |c| c.dpi[*stage] = (*x).clamp(g3::DPI_MIN, g3::DPI_MAX))?;
        }
        Cmd::Stage(n) => edit_g3(m, |c| c.dpi_index = (*n).min(c.dpi_count.saturating_sub(1)))?,
        Cmd::Rate(index) => edit_g3(m, |c| c.rate = (*index).min(g3::RATES.len() as u8 - 1))?,
        Cmd::Debounce(ms) => edit_g3(m, |c| c.debounce_ms = (*ms).min(30))?,
        Cmd::Sleep(min) => edit_g3(m, |c| c.sleep_min = (*min).min(100))?,
        Cmd::Flags { lod_index, angle_snap, .. } => edit_g3(m, |c| {
            c.lod = if *lod_index == 0 { 1 } else { 2 };
            c.sensor = if *angle_snap { c.sensor | 1 } else { c.sensor & !1 };
        })?,
        Cmd::GameMode(_) | Cmd::Rotate(_) | Cmd::ButtonSet(..) | Cmd::ButtonResetAll
        | Cmd::ProfileSwitch(_) | Cmd::ProfileRename(..) | Cmd::ProfileSaveLocal(_)
        | Cmd::ProfileApplyLocal(..) | Cmd::ProfileDeleteLocal(_) | Cmd::ProfileExport(..)
        | Cmd::ProfileImport(_) | Cmd::DpiCount(_) | Cmd::DpiSplitToggle(_) | Cmd::DpiReset
        | Cmd::MacroSave(_) | Cmd::MacroDelete(_) | Cmd::MacroBind(..) | Cmd::MacroExport(..)
        | Cmd::MacroImport(_) | Cmd::MouseLightWrite(_) | Cmd::Backup(_) | Cmd::Restore(_)
        | Cmd::FactoryReset | Cmd::DockWrite(_) | Cmd::DockSyncBattery | Cmd::DockReset => {
            return Err(tr("This mouse does not support that."));
        }
    }
    read_g3(m)
}

fn apply_v3(m: &Mouse, cmd: &Cmd, _status: &mut Option<String>) -> Result<Snapshot, String> {
    let spec = v3::model_spec(m.pid, &m.name);
    match cmd {
        Cmd::Refresh => {}
        Cmd::Preset(name) => {
            let p = preset::get(name).ok_or_else(|| format!("no preset {name:?}"))?;
            backup_v3_once(m)?;
            v3::apply_preset(m, &p).map_err(str_err)?;
        }
        Cmd::ProfileSwitch(slot) => v3::set_profile(&m.dev, *slot).map_err(str_err)?,
        Cmd::DpiXy { stage, x, y } => {
            if *stage >= v3::DPI_STAGES {
                return Err(tr("DPI stage is out of range"));
            }
            let cx = (*x).clamp(v3::DPI_MIN, spec.dpi_max);
            let cy = (*y).clamp(v3::DPI_MIN, spec.dpi_max);
            edit_v3_dpi(m, |d| {
                d.dpi[*stage] = cx;
                d.dpi_y[*stage] = cy;
            })?;
        }
        Cmd::Stage(n) => {
            edit_v3_dpi(m, |d| d.dpi_index = (*n).min(d.dpi_count.saturating_sub(1)))?;
            v3::edit_common(m, |c| c.dpi_index = *n).map_err(str_err)?;
        }
        Cmd::Rate(index) => {
            let idx = (*index).min(spec.rates.len() as u8 - 1);
            let wired = !v3::is_dongle(m.pid);
            edit_v3_common(m, |c| {
                if wired {
                    c.usb_rate = idx;
                } else {
                    c.wireless_rate = idx;
                }
            })?;
        }
        Cmd::Debounce(ms) => {
            let v = (*ms).min(30);
            edit_v3_common(m, |c| {
                c.left_debounce_ms = v;
                c.right_debounce_ms = v;
            })?;
        }
        Cmd::Sleep(min) => {
            let v = (*min).min(60);
            edit_v3_common(m, |c| c.set_sleep_minutes(v))?;
        }
        Cmd::Flags { lod_index, ripple, angle_snap, motion_sync } => {
            edit_v3_common(m, |c| {
                c.set_perf_flags(*ripple, *angle_snap, *motion_sync);
                if spec.lod != v3::LodKind::FiveStep {
                    c.set_sensor_lod_index(spec.lod, *lod_index);
                }
            })?;
            if spec.lod == v3::LodKind::FiveStep {
                v3::set_lod(m, *lod_index).map_err(str_err)?;
            }
        }
        Cmd::GameMode(mode) => edit_v3_common(m, |c| c.set_game_mode(*mode))?,
        Cmd::Rotate(_) | Cmd::ButtonSet(..) | Cmd::ButtonResetAll | Cmd::ProfileRename(..)
        | Cmd::ProfileSaveLocal(_) | Cmd::ProfileApplyLocal(..) | Cmd::ProfileDeleteLocal(_)
        | Cmd::ProfileExport(..) | Cmd::ProfileImport(_) | Cmd::DpiCount(_) | Cmd::DpiSplitToggle(_)
        | Cmd::DpiReset | Cmd::MacroSave(_) | Cmd::MacroDelete(_) | Cmd::MacroBind(..)
        | Cmd::MacroExport(..) | Cmd::MacroImport(_) | Cmd::MouseLightWrite(_) | Cmd::Backup(_)
        | Cmd::Restore(_) | Cmd::FactoryReset | Cmd::DockWrite(_) | Cmd::DockSyncBattery
        | Cmd::DockReset => return Err(tr("This mouse does not support that.")),
    }
    read_v3(m)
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

fn read_g3(m: &Mouse) -> Result<Snapshot, String> {
    let c = g3::Config::read(&m.dev).map_err(str_err)?;
    if c.stub {
        return Err("this node is not serving the mouse's live config; plug the mouse in with the cable".into());
    }
    let wired = m.pid == 0x418c;
    let (battery, charging) = g3::battery(&m.dev).unwrap_or((0, false));
    let preset = preset::all().into_iter().find(|(_, p)| c.matches_preset(p)).map(|(n, _)| n);
    Ok(Snapshot {
        present: true,
        family: Family::G3,
        wired,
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
        dpi: pad_dpi(c.dpi),
        dpi_y: pad_dpi(c.dpi),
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

fn read_v3(m: &Mouse) -> Result<Snapshot, String> {
    let spec = v3::model_spec(m.pid, &m.name);
    let info = v3::info(&m.dev).map_err(str_err)?;
    let full = v3::FullConfig::read(m).map_err(str_err)?;
    let wired = !v3::is_dongle(m.pid);
    let preset = preset::all()
        .into_iter()
        .find(|(_, p)| full.matches_preset(p, spec))
        .map(|(n, _)| n);
    let rate = if wired { full.common.usb_rate } else { full.common.wireless_rate };
    Ok(Snapshot {
        present: true,
        family: Family::V3,
        wired,
        dpi_min: v3::DPI_MIN,
        dpi_max: spec.dpi_max,
        rates: spec.rates,
        lod_labels: spec.lod_labels(),
        model: m.name.clone(),
        usb_id: format!("{:04x}:{:04x}", m.vid, m.pid),
        firmware: v3::version(&m.dev, 0).map(|v| format!("V{v}")).unwrap_or_default(),
        receiver_fw: if wired {
            String::new()
        } else {
            v3::version(&m.dev, 1).map(|v| format!("V{v}")).unwrap_or_default()
        },
        link: if wired { "wired" } else { "2.4 GHz" }.into(),
        online: wired || info.connect_status != 0 || info.battery > 0,
        battery: info.battery,
        charging: info.charging,
        profile_index: full.common.profile_index,
        dpi: pad_dpi(full.dpi.dpi),
        dpi_y: pad_dpi(full.dpi.dpi_y),
        enabled_stages: full.dpi.dpi_count,
        stage: full.dpi.dpi_index,
        rate,
        debounce: full.common.left_debounce_ms,
        sleep: full.common.effective_sleep_min(),
        ripple: full.common.ripple(),
        angle_snap: full.common.angle_snap(),
        motion_sync: full.common.motion_sync(),
        lod: full.lod_index,
        game_mode: full.common.game_mode(),
        max_game_mode: 3,
        rotate_deg: full.common.rotate_val.saturating_mul(4),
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
    let wired = id.connect_mode != 1;
    let stage = c.link_dpi_stage(wired).min(DPI_STAGES as u8 - 1);
    let rate = c.link_rate_index(wired);
    let live = Preset {
        stage,
        dpi: dpi[stage as usize],
        rate_hz: proto::rate_hz(rate).unwrap_or(0),
        lod: preset::lod_code_from_wire(lod_wire),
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
    let mouse_light = if L7ModelSpec::has_mouse_dock_rgb(id.pid, m.pid) {
        proto::read_mouse_light(dev).ok()
    } else {
        None
    };
    Ok(Snapshot {
        present: true,
        family: Family::L7,
        wired,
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
        profile_names: profile::onboard_names(dev),
        dpi,
        dpi_y,
        enabled_stages: c.enabled_stages().clamp(1, DPI_STAGES as u8),
        split_xy: c.has_split_xy(),
        supports_xy: c.supports_xy_dpi(),
        stage,
        rate,
        debounce: c.debounce_ms(),
        sleep: c.sleep_minutes(),
        ripple,
        angle_snap,
        motion_sync,
        lod: lod_index,
        game_mode,
        max_game_mode,
        rotate_deg: c.rotate_deg(),
        buttons: buttons::buttons_from_config(&c, Some(dev)),
        preset,
        dock: MagDock::open().ok().and_then(|d| d.read_state().ok()),
        mouse_light,
        local_profiles: profile::list_profiles(),
        local_macros: buttons::list_macros(),
        ..Default::default()
    })
}

fn pad_dpi<const N: usize>(src: [u16; N]) -> [u16; DPI_STAGES] {
    let mut out = [0; DPI_STAGES];
    let n = N.min(DPI_STAGES);
    out[..n].copy_from_slice(&src[..n]);
    out
}
