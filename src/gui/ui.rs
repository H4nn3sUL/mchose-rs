//! Pages. Layout is in logical pixels. Hits are recorded while drawing.

use super::draw::{Paint, Theme};
use super::i18n::{self, tr};
use super::session::{Cmd, Snapshot};
use super::settings::{self, OnConnect, Prefs, ThemePref};
use mchose::buttons::{self, ButtonBinding, ButtonSlot, Macro, MacroMode, MacroStep};
use mchose::device::Family;
use mchose::dock::{self, DockDirection, DockMode, DockState};
use mchose::preset;
use mchose::proto::{MouseLight, DPI_STAGES};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Dpi,
    Buttons,
    Light,
    Sensor,
    Profiles,
    Settings,
}

impl Page {
    pub fn key(self) -> &'static str {
        match self {
            Page::Overview => "overview",
            Page::Dpi => "dpi",
            Page::Buttons => "buttons",
            Page::Light => "light",
            Page::Sensor => "sensor",
            Page::Profiles => "profiles",
            Page::Settings => "settings",
        }
    }
    pub fn from_key(s: &str) -> Self {
        match s {
            "dpi" => Page::Dpi,
            "buttons" => Page::Buttons,
            "light" => Page::Light,
            "sensor" => Page::Sensor,
            "profiles" => Page::Profiles,
            "settings" => Page::Settings,
            _ => Page::Overview,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Dpi => "DPI",
            Page::Buttons => "Buttons",
            Page::Light => "Lighting",
            Page::Sensor => "Sensor",
            Page::Profiles => "Profiles",
            Page::Settings => "Settings",
        }
    }
}

pub enum Act {
    Cmd(Cmd),
    Hide,
    Quit,
    Copy,
    OpenDir,
    Autostart(bool),
    SavePrefs,
}

pub struct View {
    pub page: Page,
    pub scroll: f32,
    pub max_scroll: f32,
    pub slot: usize,
    pub cat: u8,
    pub search: String,
    pub hotkey: String,
    pub macro_name: String,
    pub macro_steps: String,
    pub macro_mode: u8,
    pub profile_name: String,
    pub path: String,
    pub focus: Option<String>,
    pub drag: Option<String>,
    pub confirm_reset: bool,
    pub status: String,
    hits: Vec<(f32, f32, f32, f32, String)>,
}

impl View {
    pub fn new(page: &str) -> Self {
        Self {
            page: Page::from_key(page),
            scroll: 0.0,
            max_scroll: 0.0,
            slot: 0,
            cat: 0,
            search: String::new(),
            hotkey: String::new(),
            macro_name: String::new(),
            macro_steps: "tap:A, delay:40, tap:B".into(),
            macro_mode: 0,
            profile_name: String::new(),
            path: String::new(),
            focus: None,
            drag: None,
            confirm_reset: false,
            status: String::new(),
            hits: Vec::new(),
        }
    }

    pub fn pages(state: &Snapshot) -> Vec<Page> {
        let mut p = vec![Page::Overview, Page::Dpi];
        if state.family == Family::L7 {
            p.push(Page::Buttons);
        }
        if state.dock.is_some() || state.mouse_light.is_some() {
            p.push(Page::Light);
        }
        p.push(Page::Sensor);
        if state.family == Family::L7 {
            p.push(Page::Profiles);
        }
        p.push(Page::Settings);
        p
    }

    pub fn draw(&mut self, paint: &mut Paint, state: &Snapshot, prefs: &Prefs, busy: bool) {
        let theme = Theme::new(paint.dark);
        let w = paint.logical_w();
        let h = paint.logical_h();
        paint.clear(theme.bg);
        paint.rect(0.0, 0.0, 208.0, h, theme.side);
        paint.rect(208.0, 0.0, 1.0, h, theme.line);
        self.mouse_mark(paint, &theme);
        paint.text(56.0, 22.0, 18.0, theme.ink, "mchose");
        paint.text(56.0, 42.0, 11.0, theme.muted, "2.0");
        let pages = Self::pages(state);
        if !pages.contains(&self.page) {
            self.page = Page::Overview;
        }
        let mut y = 88.0;
        for page in &pages {
            let on = *page == self.page;
            if on {
                paint.rrect(12.0, y, 184.0, 32.0, 8.0, theme.chip);
            }
            paint.text(24.0, y + 8.0, 13.0, if on { theme.ink } else { theme.muted }, &tr(page.label()));
            paint.hit(12.0, y, 184.0, 32.0, format!("page:{}", page.key()));
            y += 36.0;
        }
        if state.present {
            let label = if state.charging {
                format!("{}% · {}", state.battery, tr("Charging"))
            } else if state.online {
                format!("{}%", state.battery)
            } else {
                tr("Offline")
            };
            paint.text(20.0, h - 36.0, 12.0, theme.muted, &label);
            let bw = 168.0 * (state.battery as f32 / 100.0);
            paint.rrect(20.0, h - 18.0, 168.0, 4.0, 2.0, theme.line);
            let col = if state.battery < 20 && !state.charging { theme.bad } else { theme.good };
            if bw > 2.0 {
                paint.rrect(20.0, h - 18.0, bw, 4.0, 2.0, col);
            }
        }
        let x = 228.0;
        let cw = (w - 248.0).max(420.0);
        paint.text(x, 20.0, 22.0, theme.ink, &tr(self.page.label()));
        if busy {
            paint.text(x + 160.0, 26.0, 12.0, theme.muted, &tr("Refresh"));
        }
        if !self.status.is_empty() {
            paint.text(x, 48.0, 12.0, theme.muted, &self.status);
        }
        let cy = 72.0 - self.scroll;
        let bottom = match self.page {
            Page::Overview => self.overview(paint, &theme, state, x, cy, cw),
            Page::Dpi => self.dpi(paint, &theme, state, x, cy, cw),
            Page::Buttons => self.buttons(paint, &theme, state, x, cy, cw),
            Page::Light => self.light(paint, &theme, state, x, cy, cw),
            Page::Sensor => self.sensor(paint, &theme, state, x, cy, cw),
            Page::Profiles => self.profiles(paint, &theme, state, x, cy, cw),
            Page::Settings => self.settings(paint, &theme, state, prefs, x, cy, cw),
        };
        self.max_scroll = (bottom + self.scroll - h + 24.0).max(0.0);
        let _ = cy;
    }

    fn mouse_mark(&self, paint: &mut Paint, theme: &Theme) {
        paint.rrect(18.0, 18.0, 28.0, 40.0, 12.0, theme.chip);
        paint.rect(31.0, 22.0, 1.0, 14.0, theme.muted);
        paint.rrect(24.0, 40.0, 6.0, 6.0, 3.0, theme.good);
    }

    fn card(&self, paint: &mut Paint, theme: &Theme, x: f32, y: f32, w: f32, h: f32) {
        paint.rrect(x, y, w, h, 10.0, theme.card);
    }

    fn overview(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, y: f32, w: f32) -> f32 {
        if !state.present {
            self.card(paint, theme, x, y, w, 160.0);
            paint.text(x + 20.0, y + 28.0, 16.0, theme.ink, &tr("Looking for a MCHOSE mouse…"));
            paint.text(x + 20.0, y + 56.0, 13.0, theme.muted, &tr("Retry"));
            self.button(paint, theme, x + 20.0, y + 88.0, 120.0, "retry", &tr("Retry"), true);
            return y + 180.0;
        }
        self.card(paint, theme, x, y, w, 168.0);
        let dpi = state.dpi.get(state.stage as usize).copied().unwrap_or(0);
        paint.text(x + 20.0, y + 18.0, 12.0, theme.muted, "DPI");
        paint.text(x + 20.0, y + 36.0, 40.0, theme.ink, &dpi.to_string());
        let link = if state.online { &state.link } else { "offline" };
        paint.text(x + 20.0, y + 92.0, 13.0, if state.online { theme.good } else { theme.warn }, link);
        paint.text(x + 120.0, y + 92.0, 13.0, theme.muted, &state.model);
        let rate = state.rates.get(state.rate as usize).copied().unwrap_or(0);
        paint.text(x + 20.0, y + 116.0, 13.0, theme.ink, &format!("{rate} Hz"));
        paint.text(x + 120.0, y + 116.0, 13.0, theme.muted, &format!("{}%", state.battery));
        let mut y = y + 184.0;
        y = self.stage_row(paint, theme, state, x, y, w);
        y += 8.0;
        let names: Vec<(String, bool)> = preset::all().into_iter().map(|(n, _)| (n.clone(), state.preset.as_deref() == Some(n.as_str()))).collect();
        if !names.is_empty() {
            paint.text(x, y, 12.0, theme.muted, &tr("Preset"));
            y += 22.0;
            y = self.wrap(paint, theme, x, y, w, &names.iter().map(|(n, on)| (format!("preset:{n}"), n.clone(), *on)).collect::<Vec<_>>());
        }
        y += 12.0;
        self.card(paint, theme, x, y, w, 92.0);
        let rows = [
            (tr("Device"), state.model.clone()),
            (tr("Link"), state.usb_id.clone()),
            (tr("Firmware"), format!("{}  {}", state.firmware, state.receiver_fw)),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            paint.text(x + 16.0, y + 14.0 + i as f32 * 24.0, 12.0, theme.muted, k);
            paint.text(x + 120.0, y + 14.0 + i as f32 * 24.0, 12.0, theme.ink, v);
        }
        y + 108.0
    }

    fn dpi(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, mut y: f32, w: f32) -> f32 {
        if !state.present {
            return self.overview(paint, theme, state, x, y, w);
        }
        if state.family == Family::L7 {
            paint.text(x, y, 12.0, theme.muted, &tr("Stages"));
            y += 22.0;
            let items: Vec<_> = (1..=DPI_STAGES).map(|n| (format!("count:{n}"), n.to_string(), state.enabled_stages as usize == n)).collect();
            y = self.wrap(paint, theme, x, y, w, &items);
            y += 8.0;
        }
        if state.supports_xy {
            self.check(paint, theme, x, y, "split", &tr("Independent X / Y DPI"), state.split_xy);
            y += 32.0;
        }
        y = self.stage_row(paint, theme, state, x, y, w);
        y += 8.0;
        let stage = state.stage as usize;
        let xv = state.dpi.get(stage).copied().unwrap_or(state.dpi_min);
        y = self.slider(paint, theme, x, y, w, "dpix", state.dpi_min as i32, state.dpi_max as i32, xv as i32, "X");
        if state.split_xy {
            let yv = state.dpi_y.get(stage).copied().unwrap_or(xv);
            y = self.slider(paint, theme, x, y, w, "dpiy", state.dpi_min as i32, state.dpi_max as i32, yv as i32, &tr("Y axis"));
        }
        if state.family == Family::L7 {
            self.button(paint, theme, x, y, 140.0, "dpi-reset", &tr("Reset DPI"), false);
            y += 40.0;
        }
        y
    }

    fn buttons(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, mut y: f32, w: f32) -> f32 {
        if state.family != Family::L7 || !state.present {
            paint.text(x, y, 14.0, theme.muted, &tr("This mouse does not support that."));
            return y + 40.0;
        }
        let slots: Vec<_> = ButtonSlot::ALL.iter().enumerate().map(|(i, s)| (format!("slot:{i}"), tr(s.label()), i == self.slot)).collect();
        y = self.wrap(paint, theme, x, y, w, &slots);
        y += 8.0;
        let slot = ButtonSlot::ALL.get(self.slot).copied().unwrap_or(ButtonSlot::Left);
        let current = state.buttons.get(slot as usize).cloned().unwrap_or(ButtonBinding::Default);
        paint.text(x, y, 13.0, theme.ink, &current.label_for(slot));
        y += 28.0;
        let cats = ["Mouse", "DPI", "Keyboard", "Hotkey", "Media", "System", "Profiles", "Macros"];
        let cat_items: Vec<_> = cats.iter().enumerate().map(|(i, n)| (format!("cat:{i}"), tr(n), self.cat == i as u8)).collect();
        y = self.wrap(paint, theme, x, y, w, &cat_items);
        y += 8.0;
        y = self.button_actions(paint, theme, state, slot, x, y, w);
        y += 8.0;
        self.button(paint, theme, x, y, 120.0, "btn-off", &tr("Disable"), false);
        self.button(paint, theme, x + 128.0, y, 160.0, "btn-default", &tr("Restore defaults"), false);
        self.button(paint, theme, x + 296.0, y, 140.0, "btn-reset-all", &tr("Buttons"), false);
        y + 48.0
    }

    fn button_actions(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, slot: ButtonSlot, x: f32, mut y: f32, w: f32) -> f32 {
        match self.cat {
            0 => {
                let items: Vec<_> = buttons::MouseAction::ALL.iter().map(|a| (format!("ma:{}", a.label()), tr(a.label()), false)).collect();
                self.wrap(paint, theme, x, y, w, &items)
            }
            1 => {
                let items: Vec<_> = buttons::DpiAction::ALL.iter().map(|a| (format!("da:{}", a.label()), tr(a.label()), false)).collect();
                self.wrap(paint, theme, x, y, w, &items)
            }
            2 => {
                y = self.field(paint, theme, x, y, w.min(280.0), "search", &self.search.clone(), &tr("Search"));
                let q = self.search.to_ascii_lowercase();
                let items: Vec<_> = buttons::HID_KEYS.iter().filter(|(name, _)| q.is_empty() || name.to_ascii_lowercase().contains(&q)).take(48).map(|(name, code)| (format!("key:{code}"), (*name).to_string(), false)).collect();
                self.wrap(paint, theme, x, y, w, &items)
            }
            3 => {
                y = self.field(paint, theme, x, y, w.min(280.0), "hotkey", &self.hotkey.clone(), &tr("Hotkey"));
                let items: Vec<_> = buttons::HOTKEY_PRESETS.iter().map(|(name, _)| (format!("hk:{name}"), (*name).to_string(), false)).collect();
                y = self.wrap(paint, theme, x, y, w, &items);
                self.button(paint, theme, x, y, 100.0, "hk-apply", &tr("Bind"), true);
                y + 36.0
            }
            4 => {
                let items: Vec<_> = buttons::MediaAction::ALL.iter().map(|a| (format!("med:{}", a.label()), tr(a.label()), false)).collect();
                self.wrap(paint, theme, x, y, w, &items)
            }
            5 => {
                let items: Vec<_> = buttons::SystemAction::ALL.iter().map(|a| (format!("sys:{}", a.label()), tr(a.label()), false)).collect();
                self.wrap(paint, theme, x, y, w, &items)
            }
            6 => {
                let items: Vec<_> = buttons::ProfileSwitchAction::ALL.iter().map(|a| (format!("ps:{}", a.label()), tr(a.label()), false)).collect();
                self.wrap(paint, theme, x, y, w, &items)
            }
            _ => {
                y = self.field(paint, theme, x, y, 200.0, "mac-name", &self.macro_name.clone(), &tr("Name"));
                let modes = [tr("Once"), tr("Hold"), tr("Toggle")];
                let items: Vec<_> = modes.iter().enumerate().map(|(i, n)| (format!("mm:{i}"), n.clone(), self.macro_mode == i as u8)).collect();
                y = self.wrap(paint, theme, x, y, w, &items);
                y = self.field(paint, theme, x, y, w, "mac-steps", &self.macro_steps.clone(), &tr("Steps"));
                self.button(paint, theme, x, y, 90.0, "mac-save", &tr("Save"), true);
                self.button(paint, theme, x + 98.0, y, 90.0, "mac-bind", &tr("Bind"), true);
                y += 40.0;
                let names: Vec<_> = state.local_macros.iter().map(|m| (format!("mac:{}", m.name), m.name.clone(), false)).collect();
                y = self.wrap(paint, theme, x, y, w, &names);
                self.button(paint, theme, x, y, 100.0, "mac-del", &tr("Delete"), false);
                let _ = slot;
                y + 40.0
            }
        }
    }

    fn light(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, mut y: f32, w: f32) -> f32 {
        if let Some(dock) = state.dock.clone() {
            paint.text(x, y, 13.0, theme.ink, &format!("{}  {}", tr("Dock"), dock.firmware));
            y += 24.0;
            let items: Vec<_> = DockMode::ALL.iter().map(|m| (format!("dm:{}", m.cli_name()), tr(&m.to_string()), dock.mode == *m)).collect();
            y = self.wrap(paint, theme, x, y, w, &items);
            y = self.slider(paint, theme, x, y, w, "dock-br", 1, 5, dock.brightness as i32, &tr("Brightness"));
            if dock.mode.uses_speed() {
                y = self.slider(paint, theme, x, y, w, "dock-sp", 1, 5, dock.speed as i32, &tr("Speed"));
            }
            if dock.mode.uses_color() {
                let colors: Vec<_> = dock::DOCK_PALETTE.iter().enumerate().map(|(i, c)| (format!("dcol:{i}"), format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]), dock.color == *c)).collect();
                y = self.wrap(paint, theme, x, y, w, &colors);
            }
            if dock.mode.uses_direction() {
                let dirs = [(DockDirection::CounterClockwise, "ccw"), (DockDirection::Clockwise, "cw")];
                let items: Vec<_> = dirs.iter().map(|(d, n)| (format!("dd:{}", d.cli_name()), (*n).to_string(), dock.direction == *d)).collect();
                y = self.wrap(paint, theme, x, y, w, &items);
            }
            self.button(paint, theme, x, y, 150.0, "dock-sync", &tr("Sync to battery"), false);
            self.button(paint, theme, x + 158.0, y, 140.0, "dock-reset", &tr("Reset lighting"), false);
            y += 48.0;
        } else {
            paint.text(x, y, 13.0, theme.muted, &tr("No dock"));
            y += 28.0;
        }
        if let Some(light) = state.mouse_light.clone() {
            paint.text(x, y, 13.0, theme.ink, &tr("Mouse light"));
            y += 24.0;
            let modes = [(6u8, "steady"), (2, "breath"), (1, "battery"), (3, "trigger"), (4, "cycle"), (5, "twinkle"), (7, "flow")];
            let items: Vec<_> = modes.iter().map(|(id, n)| (format!("ml:{id}"), (*n).to_string(), light.id == *id)).collect();
            y = self.wrap(paint, theme, x, y, w, &items);
            y = self.slider(paint, theme, x, y, w, "ml-br", 0, 100, light.brightness as i32, &tr("Brightness"));
            if matches!(light.id, 3 | 5) {
                y = self.slider(paint, theme, x, y, w, "ml-sp", 0, 2, light.speed as i32, &tr("Speed"));
            }
            let colors: Vec<_> = dock::DOCK_PALETTE.iter().enumerate().map(|(i, c)| (format!("mcol:{i}"), format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]), light.color == *c)).collect();
            y = self.wrap(paint, theme, x, y, w, &colors);
            y
        } else {
            y
        }
    }

    fn sensor(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, mut y: f32, w: f32) -> f32 {
        if !state.present {
            return self.overview(paint, theme, state, x, y, w);
        }
        let names: Vec<_> = preset::all().into_iter().map(|(n, _)| (format!("preset:{n}"), n.clone(), state.preset.as_deref() == Some(n.as_str()))).collect();
        y = self.wrap(paint, theme, x, y, w, &names);
        y += 8.0;
        if state.max_game_mode >= 3 && state.family != Family::G3 {
            let modes = [(1u8, "Performance"), (2, "Esports"), (3, "Extreme")];
            let items: Vec<_> = modes.iter().filter(|(n, _)| *n <= state.max_game_mode).map(|(n, l)| (format!("gm:{n}"), tr(l), state.game_mode == *n)).collect();
            paint.text(x, y, 12.0, theme.muted, &tr("Game mode"));
            y += 20.0;
            y = self.wrap(paint, theme, x, y, w, &items);
        }
        paint.text(x, y, 12.0, theme.muted, &tr("Report rate"));
        y += 20.0;
        let rates: Vec<_> = state.rates.iter().enumerate().map(|(i, r)| (format!("rate:{i}"), format!("{r}"), state.rate as usize == i)).collect();
        y = self.wrap(paint, theme, x, y, w, &rates);
        if !state.lod_labels.is_empty() {
            paint.text(x, y, 12.0, theme.muted, &tr("Lift-off"));
            y += 20.0;
            let lods: Vec<_> = state.lod_labels.iter().enumerate().map(|(i, l)| (format!("lod:{i}"), (*l).to_string(), state.lod as usize == i)).collect();
            y = self.wrap(paint, theme, x, y, w, &lods);
        }
        if state.family != Family::G3 {
            self.check(paint, theme, x, y, "motion", &tr("Motion sync"), state.motion_sync);
            y += 28.0;
            self.check(paint, theme, x, y, "ripple", &tr("Ripple"), state.ripple);
            y += 28.0;
        }
        self.check(paint, theme, x, y, "angle", &tr("Angle snap"), state.angle_snap);
        y += 32.0;
        if state.family == Family::L7 {
            y = self.slider(paint, theme, x, y, w, "rotate", -30, 30, state.rotate_deg as i32, &tr("Rotation"));
        }
        let sleep_max = if state.family == Family::V3 { 60 } else { 100 };
        y = self.slider(paint, theme, x, y, w, "debounce", 0, 30, state.debounce as i32, &tr("Debounce"));
        self.slider(paint, theme, x, y, w, "sleep", 0, sleep_max, state.sleep as i32, &tr("Sleep"))
    }

    fn profiles(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, mut y: f32, w: f32) -> f32 {
        if state.family != Family::L7 {
            paint.text(x, y, 14.0, theme.muted, &tr("This mouse does not support that."));
            return y + 40.0;
        }
        paint.text(x, y, 12.0, theme.muted, &tr("Onboard"));
        y += 22.0;
        for i in 0..3 {
            let name = state.profile_names.get(i).map(|s| s.as_str()).unwrap_or("");
            let label = if name.is_empty() { format!("{} {}", tr("Slot"), i + 1) } else { name.to_string() };
            let on = state.profile_index as usize == i;
            self.button(paint, theme, x, y, 180.0, &format!("ob:{i}"), &label, on);
            y += 36.0;
        }
        y = self.field(paint, theme, x, y, 220.0, "prof-name", &self.profile_name.clone(), &tr("Name"));
        self.button(paint, theme, x, y, 100.0, "prof-rename", &tr("Rename"), false);
        self.button(paint, theme, x + 108.0, y, 100.0, "prof-save", &tr("Save"), true);
        y += 44.0;
        paint.text(x, y, 12.0, theme.muted, &tr("Local profiles"));
        y += 22.0;
        for p in &state.local_profiles {
            let name = p.name.clone();
            self.button(paint, theme, x, y, 180.0, &format!("lp:{name}"), &name, false);
            self.button(paint, theme, x + 188.0, y, 80.0, &format!("lpa:{name}"), &tr("Apply"), false);
            self.button(paint, theme, x + 276.0, y, 80.0, &format!("lpd:{name}"), &tr("Delete"), false);
            self.button(paint, theme, x + 364.0, y, 80.0, &format!("lpx:{name}"), &tr("Export"), false);
            y += 36.0;
        }
        y = self.field(paint, theme, x, y, w.min(360.0), "path", &self.path.clone(), &tr("Or type a path"));
        self.button(paint, theme, x, y, 100.0, "import", &tr("Import"), false);
        self.button(paint, theme, x + 108.0, y, 100.0, "backup", &tr("Backup"), false);
        self.button(paint, theme, x + 216.0, y, 110.0, "restore", &tr("Restore"), false);
        y += 48.0;
        if self.confirm_reset {
            paint.text(x, y, 13.0, theme.bad, &tr("Factory reset"));
            y += 24.0;
            self.button(paint, theme, x, y, 110.0, "factory-yes", &tr("Confirm"), true);
            self.button(paint, theme, x + 118.0, y, 110.0, "factory-no", &tr("Cancel"), false);
            y += 40.0;
        } else {
            self.button(paint, theme, x, y, 140.0, "factory", &tr("Factory reset"), false);
            y += 40.0;
        }
        y
    }

    fn settings(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, prefs: &Prefs, x: f32, mut y: f32, w: f32) -> f32 {
        paint.text(x, y, 12.0, theme.muted, &tr("Appearance"));
        y += 22.0;
        let themes = [(ThemePref::System, tr("Follow system")), (ThemePref::Light, tr("Light")), (ThemePref::Dark, tr("Dark"))];
        let items: Vec<_> = themes.iter().map(|(t, l)| (format!("theme:{}", t.code()), l.clone(), prefs.theme == *t)).collect();
        y = self.wrap(paint, theme, x, y, w, &items);
        let langs: Vec<_> = i18n::Lang::ALL.iter().map(|l| (format!("lang:{}", l.code()), l.native_name().to_string(), prefs.lang == *l)).collect();
        y = self.wrap(paint, theme, x, y, w, &langs);
        y += 8.0;
        paint.text(x, y, 12.0, theme.muted, &tr("Startup"));
        y += 22.0;
        self.check(paint, theme, x, y, "autostart", &tr("Start at login"), settings::autostart_enabled());
        y += 28.0;
        self.check(paint, theme, x, y, "hidden", &tr("Start hidden"), prefs.start_hidden);
        y += 28.0;
        self.check(paint, theme, x, y, "tray", &tr("Close to tray"), prefs.close_to_tray);
        y += 36.0;
        y = self.slider(paint, theme, x, y, w, "poll", 2, 60, prefs.poll_secs as i32, &tr("Poll interval"));
        let low = if prefs.low_battery == 0 { 0 } else { prefs.low_battery as i32 };
        y = self.slider(paint, theme, x, y, w, "lowbat", 0, 40, low, &tr("Low battery"));
        paint.text(x, y, 12.0, theme.muted, &tr("Apply preset when a mouse connects"));
        y += 22.0;
        let mut connect = vec![("conn:none".into(), tr("None"), prefs.on_connect == OnConnect::None), ("conn:last".into(), tr("Last used"), prefs.on_connect == OnConnect::Last)];
        for (name, _) in preset::all() {
            connect.push((format!("conn:{name}"), name.clone(), prefs.on_connect == OnConnect::Named && prefs.connect_preset == name));
        }
        y = self.wrap(paint, theme, x, y, w, &connect);
        y += 8.0;
        self.button(paint, theme, x, y, 180.0, "opendir", &tr("Open config folder"), false);
        self.button(paint, theme, x + 188.0, y, 160.0, "copy", &tr("Copy device info"), false);
        y += 44.0;
        if state.present {
            paint.text(x, y, 12.0, theme.muted, &format!("{} · {} · {}", state.model, state.usb_id, state.firmware));
            y += 24.0;
        }
        y
    }

    fn stage_row(&mut self, paint: &mut Paint, theme: &Theme, state: &Snapshot, x: f32, y: f32, w: f32) -> f32 {
        let n = state.enabled_stages.max(1) as usize;
        let items: Vec<_> = (0..n.min(DPI_STAGES)).map(|i| {
            let dpi = state.dpi.get(i).copied().unwrap_or(0);
            (format!("stage:{i}"), format!("{}  {dpi}", i + 1), state.stage as usize == i)
        }).collect();
        self.wrap(paint, theme, x, y, w, &items)
    }

    fn wrap(&mut self, paint: &mut Paint, theme: &Theme, x: f32, mut y: f32, w: f32, items: &[(String, String, bool)]) -> f32 {
        let mut cx = x;
        let mut row_h: f32 = 0.0;
        for (id, label, on) in items {
            let tw = paint.text_width(12.0, label).max(16.0);
            let bw = tw + 22.0;
            if cx + bw > x + w && cx > x {
                y += 34.0;
                cx = x;
                row_h += 34.0;
            }
            self.chip(paint, theme, cx, y, bw, id, label, *on);
            cx += bw + 6.0;
            row_h = row_h.max(34.0);
        }
        y + row_h
    }

    fn chip(&mut self, paint: &mut Paint, theme: &Theme, x: f32, y: f32, w: f32, id: &str, label: &str, on: bool) {
        paint.rrect(x, y, w, 28.0, 8.0, if on { theme.chip_on } else { theme.chip });
        paint.text(x + 11.0, y + 7.0, 12.0, if on { theme.chip_ink } else { theme.ink }, label);
        paint.hit(x, y, w, 28.0, id.to_string());
    }

    fn button(&mut self, paint: &mut Paint, theme: &Theme, x: f32, y: f32, w: f32, id: &str, label: &str, on: bool) {
        self.chip(paint, theme, x, y, w, id, label, on);
    }

    fn check(&mut self, paint: &mut Paint, theme: &Theme, x: f32, y: f32, id: &str, label: &str, on: bool) {
        paint.rrect(x, y + 2.0, 18.0, 18.0, 5.0, if on { theme.good } else { theme.chip });
        if on {
            paint.text(x + 4.0, y + 3.0, 12.0, theme.chip_ink, "✓");
        }
        paint.text(x + 26.0, y + 3.0, 13.0, theme.ink, label);
        paint.hit(x, y, 280.0, 24.0, id.to_string());
    }

    fn field(&mut self, paint: &mut Paint, theme: &Theme, x: f32, y: f32, w: f32, id: &str, value: &str, hint: &str) -> f32 {
        let on = self.focus.as_deref() == Some(id);
        paint.rrect(x, y, w, 32.0, 8.0, theme.card);
        paint.rect(x, y + 31.0, w, 1.0, if on { theme.ink } else { theme.line });
        let shown = if value.is_empty() && !on { hint } else { value };
        let color = if value.is_empty() && !on { theme.muted } else { theme.ink };
        paint.text(x + 10.0, y + 8.0, 13.0, color, shown);
        paint.hit(x, y, w, 32.0, format!("field:{id}"));
        y + 40.0
    }

    fn slider(&mut self, paint: &mut Paint, theme: &Theme, x: f32, y: f32, w: f32, id: &str, min: i32, max: i32, value: i32, label: &str) -> f32 {
        paint.text(x, y, 12.0, theme.muted, label);
        paint.text(x + w - 64.0, y, 12.0, theme.ink, &value.to_string());
        let yb = y + 22.0;
        paint.rrect(x, yb, w, 6.0, 3.0, theme.line);
        let t = if max > min { (value - min) as f32 / (max - min) as f32 } else { 0.0 };
        paint.rrect(x, yb, (w * t).max(8.0), 6.0, 3.0, theme.ink);
        paint.disc_hit(x + w * t, yb + 3.0);
        paint.hit(x, yb - 8.0, w, 22.0, format!("slider:{id}:{min}:{max}"));
        y + 44.0
    }

    pub fn click(&mut self, x: f32, y: f32, state: &Snapshot, prefs: &mut Prefs) -> Option<Act> {
        let id = self.hits.iter().rev().find(|h| x >= h.0 && y >= h.1 && x < h.0 + h.2 && y < h.1 + h.3).map(|h| h.4.clone())?;
        self.focus = None;
        if let Some(rest) = id.strip_prefix("page:") {
            self.page = Page::from_key(rest);
            self.scroll = 0.0;
            prefs.page = self.page.key().into();
            return Some(Act::SavePrefs);
        }
        if let Some(rest) = id.strip_prefix("field:") {
            self.focus = Some(rest.to_string());
            return None;
        }
        if let Some(rest) = id.strip_prefix("slider:") {
            let rest = rest.to_string();
            self.drag = Some(id);
            return self.slider_at(x, &rest, state, prefs);
        }
        self.command(&id, state, prefs)
    }

    pub fn drag_to(&mut self, x: f32, state: &Snapshot, prefs: &mut Prefs) -> Option<Act> {
        let id = self.drag.clone()?;
        let rest = id.strip_prefix("slider:")?;
        self.slider_at(x, rest, state, prefs)
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    fn slider_at(&mut self, x: f32, spec: &str, state: &Snapshot, prefs: &mut Prefs) -> Option<Act> {
        let mut parts = spec.split(':');
        let name = parts.next()?;
        let min: i32 = parts.next()?.parse().ok()?;
        let max: i32 = parts.next()?.parse().ok()?;
        let hit = self.hits.iter().rev().find(|h| h.4.contains(name))?;
        let t = ((x - hit.0) / hit.2).clamp(0.0, 1.0);
        let mut value = min + ((max - min) as f32 * t).round() as i32;
        if name == "dpix" || name == "dpiy" {
            value = ((value + 25) / 50) * 50;
        }
        value = value.clamp(min, max);
        match name {
            "dpix" | "dpiy" => {
                let stage = state.stage as usize;
                let x = if name == "dpix" { value as u16 } else { state.dpi.get(stage).copied().unwrap_or(value as u16) };
                let y = if name == "dpiy" { value as u16 } else if state.split_xy { state.dpi_y.get(stage).copied().unwrap_or(x) } else { x };
                Some(Act::Cmd(Cmd::DpiXy { stage, x, y }))
            }
            "dock-br" => self.dock_edit(state, |d| d.brightness = value as u8),
            "dock-sp" => self.dock_edit(state, |d| d.speed = value as u8),
            "ml-br" => self.light_edit(state, |l| l.brightness = value as u8),
            "ml-sp" => self.light_edit(state, |l| l.speed = value as u8),
            "rotate" => Some(Act::Cmd(Cmd::Rotate(value as i8))),
            "debounce" => Some(Act::Cmd(Cmd::Debounce(value as u8))),
            "sleep" => Some(Act::Cmd(Cmd::Sleep(value as u8))),
            "poll" => {
                prefs.poll_secs = value as u64;
                Some(Act::SavePrefs)
            }
            "lowbat" => {
                prefs.low_battery = value as u8;
                Some(Act::SavePrefs)
            }
            _ => None,
        }
    }

    pub fn type_char(&mut self, ch: char) {
        let Some(id) = self.focus.clone() else { return };
        let buf = self.buf_mut(&id);
        if ch == '\u{8}' {
            buf.pop();
        } else if !ch.is_control() {
            buf.push(ch);
        }
    }

    pub fn paste(&mut self, text: &str) {
        let Some(id) = self.focus.clone() else { return };
        self.buf_mut(&id).push_str(text);
    }

    fn buf_mut(&mut self, id: &str) -> &mut String {
        match id {
            "search" => &mut self.search,
            "hotkey" => &mut self.hotkey,
            "mac-name" => &mut self.macro_name,
            "mac-steps" => &mut self.macro_steps,
            "prof-name" => &mut self.profile_name,
            _ => &mut self.path,
        }
    }

    pub fn wheel(&mut self, dy: f32) {
        self.scroll = (self.scroll - dy * 36.0).clamp(0.0, self.max_scroll);
    }

    fn command(&mut self, id: &str, state: &Snapshot, prefs: &mut Prefs) -> Option<Act> {
        if id == "retry" {
            return Some(Act::Cmd(Cmd::Refresh));
        }
        if let Some(n) = id.strip_prefix("stage:") {
            return n.parse().ok().map(|n| Act::Cmd(Cmd::Stage(n)));
        }
        if let Some(n) = id.strip_prefix("count:") {
            return n.parse().ok().map(|n| Act::Cmd(Cmd::DpiCount(n)));
        }
        if id == "split" {
            return Some(Act::Cmd(Cmd::DpiSplitToggle(!state.split_xy)));
        }
        if id == "dpi-reset" {
            return Some(Act::Cmd(Cmd::DpiReset));
        }
        if let Some(name) = id.strip_prefix("preset:") {
            prefs.last_preset = name.to_string();
            return Some(Act::Cmd(Cmd::Preset(name.to_string())));
        }
        if let Some(n) = id.strip_prefix("slot:") {
            self.slot = n.parse().unwrap_or(0);
            return None;
        }
        if let Some(n) = id.strip_prefix("cat:") {
            self.cat = n.parse().unwrap_or(0);
            return None;
        }
        let slot = ButtonSlot::ALL.get(self.slot).copied().unwrap_or(ButtonSlot::Left);
        if let Some(label) = id.strip_prefix("ma:") {
            return buttons::MouseAction::ALL.iter().find(|a| a.label() == label).map(|a| Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Mouse(*a))));
        }
        if let Some(label) = id.strip_prefix("da:") {
            return buttons::DpiAction::ALL.iter().find(|a| a.label() == label).map(|a| Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Dpi(*a))));
        }
        if let Some(code) = id.strip_prefix("key:") {
            return code.parse().ok().map(|key| Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Keyboard { mods: 0, key })));
        }
        if let Some(name) = id.strip_prefix("hk:") {
            self.hotkey = name.to_string();
            return self.bind_hotkey(slot);
        }
        if id == "hk-apply" {
            return self.bind_hotkey(slot);
        }
        if let Some(label) = id.strip_prefix("med:") {
            return buttons::MediaAction::ALL.iter().find(|a| a.label() == label).map(|a| Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Media(*a))));
        }
        if let Some(label) = id.strip_prefix("sys:") {
            return buttons::SystemAction::ALL.iter().find(|a| a.label() == label).map(|a| Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::System(*a))));
        }
        if let Some(label) = id.strip_prefix("ps:") {
            return buttons::ProfileSwitchAction::ALL.iter().find(|a| a.label() == label).map(|a| Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::ProfileSwitch(*a))));
        }
        if id == "btn-off" {
            return Some(Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Disabled)));
        }
        if id == "btn-default" {
            return Some(Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Default)));
        }
        if id == "btn-reset-all" {
            return Some(Act::Cmd(Cmd::ButtonResetAll));
        }
        if let Some(n) = id.strip_prefix("mm:") {
            self.macro_mode = n.parse().unwrap_or(0);
            return None;
        }
        if let Some(name) = id.strip_prefix("mac:") {
            self.macro_name = name.to_string();
            if let Some(m) = state.local_macros.iter().find(|m| m.name == name) {
                let _ = m;
            }
            return Some(Act::Cmd(Cmd::MacroBind(slot, name.to_string())));
        }
        if id == "mac-save" {
            return self.save_macro();
        }
        if id == "mac-bind" {
            return Some(Act::Cmd(Cmd::MacroBind(slot, self.macro_name.clone())));
        }
        if id == "mac-del" {
            return Some(Act::Cmd(Cmd::MacroDelete(self.macro_name.clone())));
        }
        if let Some(rest) = id.strip_prefix("dm:") {
            return self.dock_edit(state, |d| {
                if let Some(mode) = DockMode::ALL.iter().copied().find(|m| m.cli_name() == rest) {
                    d.mode = mode;
                }
            });
        }
        if let Some(i) = id.strip_prefix("dcol:") {
            let i: usize = i.parse().ok()?;
            let color = *dock::DOCK_PALETTE.get(i)?;
            return self.dock_edit(state, |d| d.color = color);
        }
        if let Some(name) = id.strip_prefix("dd:") {
            return self.dock_edit(state, |d| {
                d.direction = if name == "cw" { DockDirection::Clockwise } else { DockDirection::CounterClockwise };
            });
        }
        if id == "dock-sync" {
            return Some(Act::Cmd(Cmd::DockSyncBattery));
        }
        if id == "dock-reset" {
            return Some(Act::Cmd(Cmd::DockReset));
        }
        if let Some(n) = id.strip_prefix("ml:") {
            let idn: u8 = n.parse().ok()?;
            return self.light_edit(state, |l| l.id = idn);
        }
        if let Some(i) = id.strip_prefix("mcol:") {
            let i: usize = i.parse().ok()?;
            let color = *dock::DOCK_PALETTE.get(i)?;
            return self.light_edit(state, |l| {
                l.color = color;
                l.color2 = color;
            });
        }
        if let Some(n) = id.strip_prefix("rate:") {
            return n.parse().ok().map(|n| Act::Cmd(Cmd::Rate(n)));
        }
        if let Some(n) = id.strip_prefix("lod:") {
            let lod_index = n.parse().ok()?;
            return Some(Act::Cmd(Cmd::Flags { lod_index, ripple: state.ripple, angle_snap: state.angle_snap, motion_sync: state.motion_sync }));
        }
        if id == "motion" || id == "ripple" || id == "angle" {
            return Some(Act::Cmd(Cmd::Flags {
                lod_index: state.lod,
                ripple: if id == "ripple" { !state.ripple } else { state.ripple },
                angle_snap: if id == "angle" { !state.angle_snap } else { state.angle_snap },
                motion_sync: if id == "motion" { !state.motion_sync } else { state.motion_sync },
            }));
        }
        if let Some(n) = id.strip_prefix("gm:") {
            return n.parse().ok().map(|n| Act::Cmd(Cmd::GameMode(n)));
        }
        if let Some(n) = id.strip_prefix("ob:") {
            return n.parse().ok().map(|n| Act::Cmd(Cmd::ProfileSwitch(n)));
        }
        if id == "prof-rename" {
            return Some(Act::Cmd(Cmd::ProfileRename(state.profile_index, self.profile_name.clone())));
        }
        if id == "prof-save" {
            let name = if self.profile_name.is_empty() { "profile".into() } else { self.profile_name.clone() };
            return Some(Act::Cmd(Cmd::ProfileSaveLocal(name)));
        }
        if let Some(name) = id.strip_prefix("lpa:") {
            return Some(Act::Cmd(Cmd::ProfileApplyLocal(name.to_string(), state.profile_index)));
        }
        if let Some(name) = id.strip_prefix("lpd:") {
            return Some(Act::Cmd(Cmd::ProfileDeleteLocal(name.to_string())));
        }
        if let Some(name) = id.strip_prefix("lpx:") {
            return Some(Act::Cmd(Cmd::ProfileExport(name.to_string(), self.path_or_dialog(name, true))));
        }
        if let Some(name) = id.strip_prefix("lp:") {
            self.profile_name = name.to_string();
            return None;
        }
        if id == "import" {
            return Some(Act::Cmd(Cmd::ProfileImport(self.path_or_dialog("profile", false))));
        }
        if id == "backup" {
            return Some(Act::Cmd(Cmd::Backup(self.path_or_dialog("mchose-backup.bin", true))));
        }
        if id == "restore" {
            return Some(Act::Cmd(Cmd::Restore(self.path_or_dialog("mchose-backup.bin", false))));
        }
        if id == "factory" {
            self.confirm_reset = true;
            return None;
        }
        if id == "factory-no" {
            self.confirm_reset = false;
            return None;
        }
        if id == "factory-yes" {
            self.confirm_reset = false;
            return Some(Act::Cmd(Cmd::FactoryReset));
        }
        if let Some(code) = id.strip_prefix("theme:") {
            prefs.theme = ThemePref::parse(code);
            return Some(Act::SavePrefs);
        }
        if let Some(code) = id.strip_prefix("lang:") {
            if let Some(lang) = i18n::Lang::from_code(code) {
                prefs.lang = lang;
                i18n::set_lang(lang);
            }
            return Some(Act::SavePrefs);
        }
        if id == "autostart" {
            return Some(Act::Autostart(!settings::autostart_enabled()));
        }
        if id == "hidden" {
            prefs.start_hidden = !prefs.start_hidden;
            return Some(Act::SavePrefs);
        }
        if id == "tray" {
            prefs.close_to_tray = !prefs.close_to_tray;
            return Some(Act::SavePrefs);
        }
        if let Some(rest) = id.strip_prefix("conn:") {
            match rest {
                "none" => prefs.on_connect = OnConnect::None,
                "last" => prefs.on_connect = OnConnect::Last,
                name => {
                    prefs.on_connect = OnConnect::Named;
                    prefs.connect_preset = name.to_string();
                }
            }
            return Some(Act::SavePrefs);
        }
        if id == "opendir" {
            return Some(Act::OpenDir);
        }
        if id == "copy" {
            return Some(Act::Copy);
        }
        None
    }

    fn bind_hotkey(&self, slot: ButtonSlot) -> Option<Act> {
        let (mods, key) = buttons::parse_hotkey(&self.hotkey).ok()?;
        Some(Act::Cmd(Cmd::ButtonSet(slot, ButtonBinding::Keyboard { mods, key })))
    }

    fn save_macro(&self) -> Option<Act> {
        let steps = MacroStep::parse_cli(&self.macro_steps).ok()?;
        let mode = match self.macro_mode {
            1 => MacroMode::Hold,
            2 => MacroMode::Toggle,
            _ => MacroMode::Once,
        };
        let name = if self.macro_name.is_empty() { "macro".into() } else { self.macro_name.clone() };
        Some(Act::Cmd(Cmd::MacroSave(Macro { name, mode, steps })))
    }

    fn dock_edit(&self, state: &Snapshot, f: impl FnOnce(&mut DockState)) -> Option<Act> {
        let mut dock = state.dock.clone()?;
        f(&mut dock);
        Some(Act::Cmd(Cmd::DockWrite(dock)))
    }

    fn light_edit(&self, state: &Snapshot, f: impl FnOnce(&mut MouseLight)) -> Option<Act> {
        let mut light = state.mouse_light.clone()?;
        f(&mut light);
        Some(Act::Cmd(Cmd::MouseLightWrite(light)))
    }

    fn path_or_dialog(&mut self, name: &str, save: bool) -> std::path::PathBuf {
        if !self.path.is_empty() {
            return std::path::PathBuf::from(&self.path);
        }
        let picked = if save { super::plat::save_file(name) } else { super::plat::open_file() };
        if let Some(path) = picked {
            self.path = path.display().to_string();
            path
        } else {
            mchose::app_dir().join(name)
        }
    }

    pub fn take_hits(&mut self, paint: &Paint) {
        self.hits = paint.hits.iter().map(|h| (h.x, h.y, h.w, h.h, h.id.clone())).collect();
    }
}

impl Paint<'_> {
    fn disc_hit(&mut self, _x: f32, _y: f32) {}
}
