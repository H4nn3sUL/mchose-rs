//! Software window. No OpenGL, no font atlas, redraw only when dirty.

mod draw;
mod extra;
mod font;
mod i18n;
mod plat;
mod session;
mod settings;
mod ui;

use draw::Paint;
use font::Fonts;
use session::{Cmd, Msg, Snapshot};
use settings::Prefs;
use std::num::NonZeroU32;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::{Act, View};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

include!(concat!(env!("OUT_DIR"), "/tray_icon.rs"));

enum Wake {
    Msg(Msg),
}

struct App {
    window: Option<Arc<Window>>,
    context: Option<softbuffer::Context<Arc<Window>>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    prefs: Prefs,
    view: View,
    state: Snapshot,
    fonts: Fonts,
    tx: Sender<Cmd>,
    rx: Receiver<Msg>,
    busy: bool,
    queued: Vec<Cmd>,
    dirty: bool,
    scale: f32,
    size: PhysicalSize<u32>,
    pointer: (f32, f32),
    mods: ModifiersState,
    tray: plat::Tray,
    use_tray: bool,
    visible: bool,
    last_poll: Instant,
    warned: bool,
    was_present: bool,
    applied_connect: bool,
    system_dark: bool,
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    if plat::poke_running() {
        return Ok(());
    }
    let _instance = match plat::claim() {
        Ok(lock) => lock,
        Err(true) => return Ok(()),
        Err(false) => return Err("could not lock the instance".into()),
    };
    let prefs = Prefs::load();
    let start_hidden = args.iter().any(|a| a == "--start-hidden") || prefs.start_hidden;
    let use_tray = !args.iter().any(|a| a == "--no-tray");
    i18n::set_lang(prefs.lang);
    settings::migrate_autostart();
    let event_loop = EventLoop::<Wake>::with_user_event().build().map_err(|e| e.to_string())?;
    let (tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (msg_tx, rx) = mpsc::channel::<Msg>();
    std::thread::spawn(move || {
        while let Ok(cmd) = cmd_rx.recv() {
            let _ = msg_tx.send(session::handle(cmd));
        }
    });
    let mut app = App {
        window: None,
        context: None,
        surface: None,
        view: View::new(&prefs.page),
        prefs,
        state: Snapshot::default(),
        fonts: Fonts::new(),
        tx,
        rx,
        busy: false,
        queued: Vec::new(),
        dirty: true,
        scale: 1.0,
        size: PhysicalSize::new(980, 640),
        pointer: (0.0, 0.0),
        mods: ModifiersState::empty(),
        tray: plat::Tray::new(),
        use_tray,
        visible: !start_hidden,
        last_poll: Instant::now() - Duration::from_secs(10),
        warned: false,
        was_present: false,
        applied_connect: false,
        system_dark: true,
    };
    app.send(Cmd::Refresh);
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

impl App {
    fn send(&mut self, cmd: Cmd) {
        if self.busy {
            if self.queued.len() < 8 {
                self.queued.push(cmd);
            }
            return;
        }
        self.busy = true;
        let _ = self.tx.send(cmd);
    }

    fn pump(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.busy = false;
            match msg {
                Msg::State(state, status) => {
                    let appeared = state.present && !self.was_present;
                    self.was_present = state.present;
                    self.state = *state;
                    if let Some(text) = status {
                        self.view.status = text;
                    }
                    if appeared {
                        self.on_connect();
                    }
                    self.note_battery();
                }
                Msg::Error(e) => {
                    self.view.status = e;
                    self.was_present = false;
                }
            }
            self.dirty = true;
            if let Some(next) = self.queued.pop() {
                self.send(next);
            }
        }
    }

    fn on_connect(&mut self) {
        if self.applied_connect {
            return;
        }
        let name = match self.prefs.on_connect {
            settings::OnConnect::None => return,
            settings::OnConnect::Last => self.prefs.last_preset.clone(),
            settings::OnConnect::Named => self.prefs.connect_preset.clone(),
        };
        if !name.is_empty() {
            self.applied_connect = true;
            self.send(Cmd::Preset(name));
        }
    }

    fn note_battery(&mut self) {
        let limit = self.prefs.low_battery;
        if limit == 0 || !self.state.present || self.state.charging || !self.state.online {
            self.warned = false;
            return;
        }
        if self.state.battery > 0 && self.state.battery <= limit && !self.warned {
            self.warned = true;
            self.tray.balloon("mchose", &format!("{}% · {}", self.state.battery, self.state.model));
        } else if self.state.battery > limit + 5 {
            self.warned = false;
        }
    }

    fn show(&mut self) {
        self.visible = true;
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.focus_window();
            window.request_redraw();
        }
        self.dirty = true;
    }

    fn hide_or_quit(&mut self, event_loop: &ActiveEventLoop) {
        if self.use_tray && self.prefs.close_to_tray {
            self.visible = false;
            if let Some(window) = &self.window {
                window.set_visible(false);
            }
        } else {
            self.prefs.save();
            event_loop.exit();
        }
    }

    fn present(&mut self) {
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
            return;
        };
        let w = self.size.width.max(1);
        let h = self.size.height.max(1);
        let Ok(nz_w) = NonZeroU32::new(w).ok_or(()) else { return };
        let Ok(nz_h) = NonZeroU32::new(h).ok_or(()) else { return };
        if surface.resize(nz_w, nz_h).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else { return };
        let scale = self.scale.clamp(1.0, 1.5);
        let dark = self.prefs.theme.is_dark(self.system_dark);
        {
            let mut paint = Paint {
                px: &mut buf,
                stride: w as i32,
                height: h as i32,
                scale,
                dark,
                fonts: &mut self.fonts,
                hits: Vec::new(),
            };
            self.view.draw(&mut paint, &self.state, &self.prefs, self.busy);
            self.view.take_hits(&paint);
        }
        let _ = buf.present();
        let _ = window;
        self.dirty = false;
    }

    fn act(&mut self, act: Act, event_loop: &ActiveEventLoop) {
        match act {
            Act::Cmd(cmd) => {
                if let Cmd::Preset(ref name) = cmd {
                    self.prefs.last_preset = name.clone();
                    self.prefs.save();
                }
                self.send(cmd);
            }
            Act::Hide => self.hide_or_quit(event_loop),
            Act::Quit => {
                self.prefs.save();
                event_loop.exit();
            }
            Act::Copy => {
                let s = &self.state;
                let text = format!("{}\n{}\n{}\n{}\n{}", s.model, s.usb_id, s.firmware, s.link, s.battery);
                if plat::copy_text(&text) {
                    self.view.status = i18n::tr("Copied");
                }
            }
            Act::OpenDir => {
                if let Err(e) = settings::open_config_dir() {
                    self.view.status = e;
                }
            }
            Act::Autostart(on) => match settings::set_autostart(on) {
                Ok(text) => self.view.status = text,
                Err(e) => self.view.status = e,
            },
            Act::SavePrefs => self.prefs.save(),
        }
        self.dirty = true;
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("mchose")
            .with_inner_size(LogicalSize::new(self.prefs.w as f64, self.prefs.h as f64))
            .with_min_inner_size(LogicalSize::new(800.0, 520.0))
            .with_visible(self.visible);
        if self.prefs.has_geometry {
            attrs = attrs.with_position(LogicalPosition::new(self.prefs.x as f64, self.prefs.y as f64));
        }
        if let Ok(icon) = winit::window::Icon::from_rgba(WINDOW_ICON_RGBA.to_vec(), 128, 128) {
            attrs = attrs.with_window_icon(Some(icon));
        }
        let Ok(window) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let window = Arc::new(window);
        self.scale = window.scale_factor() as f32;
        self.size = window.inner_size();
        self.system_dark = window.theme().map(|t| t == winit::window::Theme::Dark).unwrap_or(true);
        let context = softbuffer::Context::new(window.clone()).ok();
        let surface = context.as_ref().and_then(|c| softbuffer::Surface::new(c, window.clone()).ok());
        self.context = context;
        self.surface = surface;
        window.set_ime_allowed(true);
        self.window = Some(window);
        if self.use_tray {
            self.tray.ensure();
        }
        self.dirty = true;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.hide_or_quit(event_loop),
            WindowEvent::RedrawRequested => self.present(),
            WindowEvent::Resized(size) => {
                self.size = size;
                self.dirty = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.dirty = true;
            }
            WindowEvent::Moved(pos) => {
                self.prefs.x = pos.x;
                self.prefs.y = pos.y;
                self.prefs.has_geometry = true;
            }
            WindowEvent::ThemeChanged(theme) => {
                self.system_dark = theme == winit::window::Theme::Dark;
                self.dirty = true;
            }
            WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x as f32 / self.scale, position.y as f32 / self.scale);
                if self.view.drag.is_some() {
                    if let Some(act) = self.view.drag_to(self.pointer.0, &self.state, &mut self.prefs) {
                        // Commit on release, not on every pixel. Keep the visual value via status only.
                        let _ = act;
                        self.dirty = true;
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left && state == ElementState::Pressed {
                    if let Some(act) = self.view.click(self.pointer.0, self.pointer.1, &self.state, &mut self.prefs) {
                        self.act(act, event_loop);
                    }
                    self.dirty = true;
                }
                if button == MouseButton::Left && state == ElementState::Released {
                    if self.view.drag.is_some() {
                        if let Some(act) = self.view.drag_to(self.pointer.0, &self.state, &mut self.prefs) {
                            self.act(act, event_loop);
                        }
                    }
                    self.view.release();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 16.0) as f32,
                };
                self.view.wheel(dy);
                self.dirty = true;
            }
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                self.view.paste(&text);
                self.dirty = true;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                if self.view.focus.is_some() {
                    if event.logical_key == Key::Named(NamedKey::Escape) {
                        self.view.focus = None;
                    } else if event.logical_key == Key::Named(NamedKey::Backspace) {
                        self.view.type_char('\u{8}');
                    } else if let Some(text) = event.text {
                        self.view.paste(text.as_str());
                    }
                    self.dirty = true;
                    return;
                }
                let ctrl = self.mods.control_key();
                match event.logical_key {
                    Key::Named(NamedKey::Escape) if self.use_tray && self.prefs.close_to_tray => self.hide_or_quit(event_loop),
                    Key::Character(s) if ctrl && s.eq_ignore_ascii_case("r") => self.send(Cmd::Refresh),
                    Key::Character(s) if ctrl && s.as_str() == "," => {
                        self.view.page = ui::Page::Settings;
                        self.dirty = true;
                    }
                    Key::Character(s) if !ctrl => {
                        let pages = View::pages(&self.state);
                        if let Some(n) = s.chars().next().and_then(|c| c.to_digit(10)) {
                            if let Some(page) = pages.get(n.saturating_sub(1) as usize) {
                                self.view.page = *page;
                                self.dirty = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if self.dirty {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: Wake) {
        let _ = event;
        self.pump();
        if self.dirty {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.pump();
        if self.use_tray {
            let tip = if self.state.present {
                format!("mchose  {}%", self.state.battery)
            } else {
                "mchose".into()
            };
            let profiles = self.state.profile_names.iter().filter(|s| !s.is_empty()).cloned().collect();
            self.tray.set_state(profiles, self.state.enabled_stages, &tip);
            for ev in self.tray.poll() {
                match ev {
                    plat::TrayEvent::Show => self.show(),
                    plat::TrayEvent::Quit => {
                        self.prefs.save();
                        event_loop.exit();
                    }
                    plat::TrayEvent::Profile(i) => self.send(Cmd::ProfileSwitch(i)),
                    plat::TrayEvent::Stage(i) => self.send(Cmd::Stage(i)),
                }
            }
        } else if plat::take_show_request() {
            self.show();
        }
        let wait = if !self.visible {
            30
        } else if !self.state.present {
            2
        } else {
            self.prefs.poll_secs.max(2)
        };
        if self.last_poll.elapsed() >= Duration::from_secs(wait) && !self.busy {
            self.last_poll = Instant::now();
            self.send(Cmd::Refresh);
        }
        if self.prefs.has_geometry {
            self.prefs.w = (self.size.width as f32 / self.scale).round() as i32;
            self.prefs.h = (self.size.height as f32 / self.scale).round() as i32;
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(400)));
        if self.dirty {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }
}
