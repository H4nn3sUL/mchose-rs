//! Window preferences and login autostart. Available with no mouse attached.

use super::i18n::{self, Lang};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemePref {
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub fn code(self) -> &'static str {
        match self {
            ThemePref::System => "system",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "light" => ThemePref::Light,
            "dark" => ThemePref::Dark,
            _ => ThemePref::System,
        }
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            ThemePref::System => system_dark,
            ThemePref::Light => false,
            ThemePref::Dark => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OnConnect {
    None,
    Last,
    Named,
}

#[derive(Clone)]
pub struct Prefs {
    pub theme: ThemePref,
    pub lang: Lang,
    pub start_hidden: bool,
    pub close_to_tray: bool,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub has_geometry: bool,
    pub poll_secs: u64,
    pub low_battery: u8,
    pub on_connect: OnConnect,
    pub connect_preset: String,
    pub last_preset: String,
    pub page: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: ThemePref::System,
            lang: i18n::system_lang(),
            start_hidden: false,
            close_to_tray: true,
            x: 80,
            y: 60,
            w: 980,
            h: 640,
            has_geometry: false,
            poll_secs: 8,
            low_battery: 20,
            on_connect: OnConnect::None,
            connect_preset: String::new(),
            last_preset: String::new(),
            page: "overview".into(),
        }
    }
}

impl Prefs {
    pub fn load() -> Self {
        let mut p = Prefs::default();
        let Ok(text) = std::fs::read_to_string(path()) else {
            return p;
        };
        let mut saw_theme = false;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "lang" => {
                    if let Some(l) = Lang::from_code(v) {
                        p.lang = l;
                    }
                }
                "theme" => {
                    p.theme = ThemePref::parse(v);
                    saw_theme = true;
                }
                "light" if !saw_theme => {
                    p.theme = if v == "1" { ThemePref::Light } else { ThemePref::Dark };
                }
                "start_hidden" => p.start_hidden = v == "1",
                "close_to_tray" => p.close_to_tray = v != "0",
                "geometry" => {
                    let n: Vec<i32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                    if n.len() == 4 && n[2] >= 800 && n[3] >= 520 {
                        p.x = n[0];
                        p.y = n[1];
                        p.w = n[2];
                        p.h = n[3];
                        p.has_geometry = true;
                    }
                }
                "poll_secs" => {
                    if let Ok(n) = v.parse::<u64>() {
                        p.poll_secs = n.clamp(2, 60);
                    }
                }
                "low_battery" => {
                    if let Ok(n) = v.parse::<u8>() {
                        p.low_battery = if n == 0 { 0 } else { n.clamp(5, 50) };
                    }
                }
                "on_connect" => match v {
                    "none" | "" => p.on_connect = OnConnect::None,
                    "last" => p.on_connect = OnConnect::Last,
                    other => {
                        p.on_connect = OnConnect::Named;
                        p.connect_preset = other.to_string();
                    }
                },
                "last_preset" => p.last_preset = v.to_string(),
                "page" => p.page = v.to_string(),
                _ => {}
            }
        }
        p
    }

    pub fn save(&self) {
        let on = match self.on_connect {
            OnConnect::None => "none".into(),
            OnConnect::Last => "last".into(),
            OnConnect::Named => self.connect_preset.clone(),
        };
        let text = format!(
            "light={}\nlang={}\ntheme={}\nstart_hidden={}\nclose_to_tray={}\ngeometry={}\npoll_secs={}\nlow_battery={}\non_connect={}\nlast_preset={}\npage={}\n",
            if self.theme == ThemePref::Light { 1 } else { 0 },
            self.lang.code(),
            self.theme.code(),
            self.start_hidden as u8,
            self.close_to_tray as u8,
            if self.has_geometry {
                format!("{},{},{},{}", self.x, self.y, self.w, self.h)
            } else {
                String::new()
            },
            self.poll_secs,
            self.low_battery,
            on,
            self.last_preset,
            self.page,
        );
        let path = path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, text);
    }
}

fn path() -> PathBuf {
    mchose::app_dir().join("ui.conf")
}

pub fn config_dir() -> PathBuf {
    mchose::app_dir()
}

pub fn open_config_dir() -> Result<(), String> {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    open_path(&dir)
}

fn open_path(path: &Path) -> Result<(), String> {
    let s = path.display().to_string();
    let status = if cfg!(windows) {
        std::process::Command::new("explorer").arg(&s).status()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(&s).status()
    } else {
        std::process::Command::new("xdg-open").arg(&s).status()
    };
    status.map_err(|e| e.to_string()).and_then(|st| {
        if st.success() {
            Ok(())
        } else {
            Err(format!("could not open {s}"))
        }
    })
}

pub fn autostart_enabled() -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let exe = exe.display().to_string();
    #[cfg(windows)]
    {
        win_value().map(|v| looks_like_us(&v) && v.contains(&exe)).unwrap_or(false)
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(linux_desktop())
            .map(|t| t.contains(&exe))
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        std::fs::read_to_string(mac_plist())
            .map(|t| t.contains(&xml_escape(&exe)))
            .unwrap_or(false)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = exe;
        false
    }
}

pub fn set_autostart(on: bool) -> Result<String, String> {
    if on {
        enable_autostart()?;
        Ok(if cfg!(windows) {
            i18n::tr("Will start with Windows")
        } else {
            i18n::tr("Will start when you sign in")
        })
    } else {
        disable_autostart()?;
        Ok(if cfg!(windows) {
            i18n::tr("Removed from Windows startup")
        } else {
            i18n::tr("Removed from login items")
        })
    }
}

/// Rewrite a leftover `mchose-gui` entry, or an entry that still points at an old exe.
pub fn migrate_autostart() {
    if !autostart_enabled() {
        let stale = cfg!(windows) && win_value().map(|v| looks_like_us(&v)).unwrap_or(false);
        if stale {
            let _ = enable_autostart();
        }
    }
}

fn looks_like_us(value: &str) -> bool {
    let v = value.to_ascii_lowercase();
    v.contains("mchose-rs") || v.contains("mchose-gui") || v.contains("mchose.exe") || v.contains("/mchose")
}

fn enable_autostart() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        let cmd = format!("\"{}\" --start-hidden", exe.display());
        win_set(&cmd)
    }
    #[cfg(target_os = "linux")]
    {
        let path = linux_desktop();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let exec = desktop_quote(&exe.display().to_string());
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=mchose\nComment=MCHOSE mouse\nExec={exec} --start-hidden\nTerminal=false\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\n"
        );
        std::fs::write(path, body).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let path = mac_plist();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let exe_s = xml_escape(&exe.display().to_string());
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>rs.mchose</string>\n  <key>ProgramArguments</key>\n  <array>\n    <string>{exe_s}</string>\n    <string>--start-hidden</string>\n  </array>\n  <key>RunAtLoad</key>\n  <true/>\n  <key>LimitLoadToSessionType</key>\n  <string>Aqua</string>\n</dict>\n</plist>\n"
        );
        std::fs::write(&path, body).map_err(|e| e.to_string())?;
        let uid = unix_uid();
        let _ = std::process::Command::new("launchctl")
            .args(["bootout", &format!("gui/{uid}/rs.mchose")])
            .status();
        let st = std::process::Command::new("launchctl")
            .args(["bootstrap", &format!("gui/{uid}"), &path.display().to_string()])
            .status()
            .map_err(|e| e.to_string())?;
        if st.success() {
            Ok(())
        } else {
            Err("the login item was written, but launchctl bootstrap failed".into())
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = exe;
        Err("autostart is not supported on this system".into())
    }
}

fn disable_autostart() -> Result<(), String> {
    #[cfg(windows)]
    {
        win_delete()
    }
    #[cfg(target_os = "linux")]
    {
        let path = linux_desktop();
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let uid = unix_uid();
        let _ = std::process::Command::new("launchctl")
            .args(["bootout", &format!("gui/{uid}/rs.mchose")])
            .status();
        let path = mac_plist();
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Ok(())
    }
}

#[cfg(windows)]
fn win_key() -> Result<winreg::RegKey, String> {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    hkcu.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .map(|(k, _)| k)
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn win_value() -> Result<String, String> {
    win_key()?
        .get_value::<String, _>("mchose-rs")
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn win_set(cmd: &str) -> Result<(), String> {
    win_key()?.set_value("mchose-rs", &cmd).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn win_delete() -> Result<(), String> {
    match win_key()?.delete_value("mchose-rs") {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(target_os = "linux")]
fn linux_desktop() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("autostart")
        .join("mchose.desktop")
}

#[cfg(target_os = "macos")]
fn mac_plist() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library")
        .join("LaunchAgents")
        .join("rs.mchose.plist")
}

#[cfg(unix)]
fn unix_uid() -> u32 {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(501)
}

pub fn desktop_quote(path: &str) -> String {
    if path.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '`' | '$' | '\'')) {
        format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$"))
    } else {
        path.to_string()
    }
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_quote_leaves_plain_paths() {
        assert_eq!(desktop_quote("/usr/bin/mchose"), "/usr/bin/mchose");
    }

    #[test]
    fn desktop_quote_wraps_spaces() {
        assert_eq!(desktop_quote("/home/a b/mchose"), "\"/home/a b/mchose\"");
    }

    #[test]
    fn xml_escape_does_not_leave_a_raw_ampersand() {
        assert_eq!(xml_escape("C:\\A & B\\mchose"), "C:\\A &amp; B\\mchose");
        assert!(!xml_escape("a<b>").contains('<'));
    }
}
