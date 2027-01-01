//! Local page for browsers that cannot use WebHID, and the same UI GitHub Pages serves.
//!
//! `mchose web` binds 127.0.0.1:9847. Firefox, Safari and anything else then
//! talk to the mouse through this process. Chromium can also open the Pages
//! site and use WebHID with no install.

use crate::device::{self, Family, Mouse};
use crate::g3;
use crate::proto::{self, MouseLight};
use crate::v3;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const INDEX: &str = include_str!("../docs/index.html");
const APP: &str = include_str!("../docs/app.js");
const CSS: &str = include_str!("../docs/style.css");

const L7_RATES: [u32; 6] = [125, 500, 1000, 2000, 4000, 8000];
const G3_RATES: [u32; 4] = [125, 250, 500, 1000];

pub fn serve() -> Result<(), String> {
    let port = std::env::args()
        .skip_while(|a| a != "web")
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(9847u16);
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("bind 127.0.0.1:{port}: {e}"))?;
    println!("mchose web  http://127.0.0.1:{port}");
    println!("leave this running, then open that address");
    for conn in listener.incoming() {
        let Ok(mut stream) = conn else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
        if let Err(e) = handle(&mut stream) {
            let _ = write_response(&mut stream, 500, "application/json", json!({"error": e}).to_string().as_bytes());
        }
    }
    Ok(())
}

fn handle(stream: &mut TcpStream) -> Result<(), String> {
    let mut buf = [0u8; 8192];
    let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&buf[..n]);
    let mut lines = text.lines();
    let request = lines.next().unwrap_or("");
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/").split('?').next().unwrap_or("/");
    let (status, kind, body) = match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => (200, "text/html; charset=utf-8", INDEX.as_bytes().to_vec()),
        ("GET", "/app.js") => (200, "text/javascript; charset=utf-8", APP.as_bytes().to_vec()),
        ("GET", "/style.css") => (200, "text/css; charset=utf-8", CSS.as_bytes().to_vec()),
        ("GET", "/api/state") => {
            let body = match snapshot() {
                Ok(v) => v.to_string(),
                Err(e) => json!({"present": false, "error": e}).to_string(),
            };
            (200, "application/json", body.into_bytes())
        }
        ("POST", "/api/apply") => {
            let raw = body_after_headers(&text);
            let value: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
            match apply(&value) {
                Ok(v) => (200, "application/json", v.to_string().into_bytes()),
                Err(e) => (400, "application/json", json!({"error": e}).to_string().into_bytes()),
            }
        }
        _ => (404, "text/plain", b"not found".to_vec()),
    };
    write_response(stream, status, kind, &body)
}

fn body_after_headers(text: &str) -> &str {
    text.split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
        .map(|(_, body)| body)
        .unwrap_or("")
}

fn write_response(stream: &mut TcpStream, status: u16, kind: &str, body: &[u8]) -> Result<(), String> {
    let reason = if status == 200 { "OK" } else if status == 400 { "Bad Request" } else { "Error" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;
    Ok(())
}

fn open() -> Result<Mouse, String> {
    device::open().map_err(|e| e.to_string())
}

fn snapshot() -> Result<Value, String> {
    let mouse = open()?;
    match mouse.family {
        Family::L7 => l7_state(&mouse),
        Family::G3 => g3_state(&mouse),
        Family::V3 => v3_state(&mouse),
    }
}

fn apply(body: &Value) -> Result<Value, String> {
    let mouse = open()?;
    match mouse.family {
        Family::L7 => l7_apply(&mouse, body)?,
        Family::G3 => g3_apply(&mouse, body)?,
        Family::V3 => v3_apply(&mouse, body)?,
    }
    // Opening the same HID node twice fails on Windows with error 87.
    match mouse.family {
        Family::L7 => l7_state(&mouse),
        Family::G3 => g3_state(&mouse),
        Family::V3 => v3_state(&mouse),
    }
}

fn link_name(mode: u8) -> &'static str {
    match mode {
        0 => "wired",
        1 => "2.4 GHz",
        2 => "bluetooth",
        _ => "unknown",
    }
}

fn light_mode(id: u8, enable: bool) -> &'static str {
    if !enable {
        return "off";
    }
    match id {
        1 => "battery",
        2 => "breath",
        4 => "cycle",
        5 => "twinkle",
        7 => "flow",
        _ => "steady",
    }
}

fn light_id(mode: &str) -> (bool, u8) {
    match mode {
        "off" => (false, 6),
        "battery" => (true, 1),
        "breath" => (true, 2),
        "cycle" => (true, 4),
        "twinkle" => (true, 5),
        "flow" => (true, 7),
        _ => (true, 6),
    }
}

fn l7_state(mouse: &Mouse) -> Result<Value, String> {
    let id = proto::identity(&mouse.dev).map_err(|e| e.to_string())?;
    let cfg = proto::Config::read(&mouse.dev).map_err(|e| e.to_string())?;
    let wireless = id.connect_mode == 1;
    let stage = if wireless { cfg.wireless_dpi_stage() } else { cfg.wired_dpi_stage() } as usize;
    let rate_i = if wireless { cfg.wireless_rate_index() } else { cfg.wired_rate_index() };
    let (ripple, angle, motion) = cfg.perf_flags();
    let light = proto::read_mouse_light(&mouse.dev).unwrap_or_default();
    Ok(json!({
        "present": true,
        "model": mouse.name,
        "family": "l7",
        "firmware": id.firmware.to_string(),
        "battery": id.battery,
        "charging": id.charging,
        "link": link_name(id.connect_mode),
        "online": id.connected,
        "dpi": cfg.dpi(stage.min(5)),
        "stage": stage,
        "rates": L7_RATES,
        "rate": proto::rate_hz(rate_i).unwrap_or(0),
        "sleep": cfg.sleep_minutes(),
        "debounce": cfg.debounce_ms(),
        "lod": cfg.lod_wire(),
        "ripple": ripple,
        "angle": angle,
        "motion": motion,
        "profile": cfg.profile(),
        "profiles": 3,
        "light": {
            "mode": light_mode(light.id, light.enable),
            "r": light.color[0],
            "g": light.color[1],
            "b": light.color[2],
            "brightness": light.brightness,
        },
    }))
}

fn l7_apply(mouse: &Mouse, body: &Value) -> Result<(), String> {
    let dev = &mouse.dev;
    if let Some(dpi) = body.get("dpi").and_then(|v| v.as_u64()) {
        let id = proto::identity(dev).map_err(|e| e.to_string())?;
        let cfg = proto::Config::read(dev).map_err(|e| e.to_string())?;
        let stage = if id.connect_mode == 1 { cfg.wireless_dpi_stage() } else { cfg.wired_dpi_stage() };
        let mut xs = [0u16; 6];
        let mut ys = [0u16; 6];
        for i in 0..6 {
            xs[i] = cfg.dpi(i);
            ys[i] = cfg.dpi_y(i);
        }
        let value = dpi as u16;
        xs[stage as usize] = value;
        ys[stage as usize] = value;
        proto::set_dpi_xy(dev, stage, cfg.enabled_stages(), &xs, &ys).map_err(|e| e.to_string())?;
    }
    if let Some(hz) = body.get("rate").and_then(|v| v.as_u64()) {
        let idx = proto::rate_index(hz as u32).ok_or_else(|| format!("unsupported rate {hz}"))?;
        proto::set_report_rate(dev, idx, idx).map_err(|e| e.to_string())?;
    }
    if let Some(minutes) = body.get("sleep").and_then(|v| v.as_u64()) {
        proto::set_sleep(dev, minutes as u8).map_err(|e| e.to_string())?;
    }
    if let Some(ms) = body.get("debounce").and_then(|v| v.as_u64()) {
        proto::set_debounce(dev, ms as u8).map_err(|e| e.to_string())?;
    }
    if let Some(slot) = body.get("profile").and_then(|v| v.as_u64()) {
        proto::set_profile(dev, slot as u8).map_err(|e| e.to_string())?;
    }
    if body.get("lod").is_some() || body.get("ripple").is_some() || body.get("angle").is_some() || body.get("motion").is_some() {
        let cfg = proto::Config::read(dev).map_err(|e| e.to_string())?;
        let (ripple, angle, motion) = cfg.perf_flags();
        let lod = body.get("lod").and_then(|v| v.as_u64()).unwrap_or(cfg.lod_wire() as u64) as u8;
        proto::set_sensor_settings(
            dev,
            lod,
            Some(body.get("ripple").and_then(|v| v.as_bool()).unwrap_or(ripple)),
            Some(body.get("angle").and_then(|v| v.as_bool()).unwrap_or(angle)),
            Some(body.get("motion").and_then(|v| v.as_bool()).unwrap_or(motion)),
            None,
            None,
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(light) = body.get("light") {
        let mut current = proto::read_mouse_light(dev).unwrap_or_default();
        apply_light(&mut current, light);
        proto::write_mouse_light(dev, &current).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn apply_light(light: &mut MouseLight, value: &Value) {
    if let Some(mode) = value.get("mode").and_then(|v| v.as_str()) {
        let (enable, id) = light_id(mode);
        light.enable = enable;
        light.id = id;
    }
    if let Some(b) = value.get("brightness").and_then(|v| v.as_u64()) {
        light.brightness = b.min(100) as u8;
    }
    let r = value.get("r").and_then(|v| v.as_u64());
    let g = value.get("g").and_then(|v| v.as_u64());
    let b = value.get("b").and_then(|v| v.as_u64());
    if r.is_some() || g.is_some() || b.is_some() {
        light.color = [
            r.unwrap_or(light.color[0] as u64) as u8,
            g.unwrap_or(light.color[1] as u64) as u8,
            b.unwrap_or(light.color[2] as u64) as u8,
        ];
    }
}

fn g3_state(mouse: &Mouse) -> Result<Value, String> {
    let raw = g3::read_raw(&mouse.dev).map_err(|e| e.to_string())?;
    let cfg = g3::Config::parse(&raw).map_err(|e| e.to_string())?;
    let (battery, charging) = g3::battery(&mouse.dev).unwrap_or((0, false));
    let online = g3::online(&mouse.dev).unwrap_or(0) != 0;
    let stage = cfg.dpi_index as usize;
    Ok(json!({
        "present": true,
        "model": mouse.name,
        "family": "g3",
        "firmware": g3::version(&mouse.dev).unwrap_or_else(|_| "unknown".into()),
        "battery": battery,
        "charging": charging,
        "link": if online { "online" } else { "offline" },
        "online": online && !cfg.stub,
        "dpi": cfg.dpi.get(stage).copied().unwrap_or(0),
        "stage": stage,
        "rates": G3_RATES,
        "rate": G3_RATES.get(cfg.rate as usize).copied().unwrap_or(0),
        "sleep": cfg.sleep_min,
        "debounce": cfg.debounce_ms,
        "lod": cfg.lod,
        "ripple": false,
        "angle": cfg.sensor & 1 != 0,
        "motion": false,
        "profile": 0,
        "profiles": 0,
        "light": Value::Null,
        "note": "G3 lighting stays in the desktop window.",
    }))
}

fn g3_apply(mouse: &Mouse, body: &Value) -> Result<(), String> {
    let raw = g3::read_raw(&mouse.dev).map_err(|e| e.to_string())?;
    let current = g3::Config::parse(&raw).map_err(|e| e.to_string())?;
    if current.stub {
        return Err("mouse is offline".into());
    }
    g3::edit(mouse, |cfg| {
        if let Some(dpi) = body.get("dpi").and_then(|v| v.as_u64()) {
            let stage = cfg.dpi_index as usize;
            if let Some(slot) = cfg.dpi.get_mut(stage) {
                *slot = dpi as u16;
            }
        }
        if let Some(hz) = body.get("rate").and_then(|v| v.as_u64()) {
            if let Some(i) = G3_RATES.iter().position(|r| *r == hz as u32) {
                cfg.rate = i as u8;
            }
        }
        if let Some(minutes) = body.get("sleep").and_then(|v| v.as_u64()) {
            cfg.sleep_min = minutes as u8;
        }
        if let Some(ms) = body.get("debounce").and_then(|v| v.as_u64()) {
            cfg.debounce_ms = ms as u8;
        }
        if let Some(lod) = body.get("lod").and_then(|v| v.as_u64()) {
            cfg.lod = if lod >= 2 { 2 } else { 1 };
        }
        if let Some(angle) = body.get("angle").and_then(|v| v.as_bool()) {
            if angle {
                cfg.sensor |= 1;
            } else {
                cfg.sensor &= !1;
            }
        }
    })
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn v3_state(mouse: &Mouse) -> Result<Value, String> {
    let spec = v3::model_spec(mouse.pid, &mouse.name);
    let info = v3::info(&mouse.dev).map_err(|e| e.to_string())?;
    let common = v3::CommonConfig::read(&mouse.dev).map_err(|e| e.to_string())?;
    let dpi = v3::DpiConfig::read(&mouse.dev, common.profile_index).map_err(|e| e.to_string())?;
    let stage = dpi.dpi_index as usize;
    let wired = !v3::is_dongle(mouse.pid);
    let rate_index = if wired { common.usb_rate } else { common.wireless_rate };
    let lod = if spec.lod == v3::LodKind::FiveStep {
        v3::read_lod(&mouse.dev, common.profile_index).unwrap_or(0)
    } else {
        common.sensor_lod_index(spec.lod)
    };
    Ok(json!({
        "present": true,
        "model": mouse.name,
        "family": "v3",
        "firmware": v3::version(&mouse.dev, 0).unwrap_or_else(|_| "unknown".into()),
        "battery": info.battery,
        "charging": info.charging,
        "link": if wired { "wired" } else { "2.4 GHz" },
        "online": wired || info.connect_status != 0 || info.battery > 0,
        "dpi": dpi.dpi.get(stage).copied().unwrap_or(0),
        "stage": stage,
        "rates": spec.rates,
        "rate": spec.rates.get(rate_index as usize).copied().unwrap_or(0),
        "sleep": if common.sleep_disabled { 0 } else { common.sleep_min },
        "debounce": common.left_debounce_ms,
        "lod": lod,
        "ripple": common.ripple(),
        "angle": common.angle_snap(),
        "motion": common.motion_sync(),
        "profile": common.profile_index,
        "profiles": 3,
        "light": Value::Null,
        "note": "V3 frames are recovered from the vendor bundle and not yet confirmed on a physical V3 mouse.",
    }))
}

fn v3_apply(mouse: &Mouse, body: &Value) -> Result<(), String> {
    if body.get("dpi").is_some() {
        v3::edit_dpi(mouse, |cfg| {
            if let Some(dpi) = body.get("dpi").and_then(|v| v.as_u64()) {
                let stage = cfg.dpi_index as usize;
                if let Some(slot) = cfg.dpi.get_mut(stage) {
                    *slot = dpi as u16;
                }
                if let Some(slot) = cfg.dpi_y.get_mut(stage) {
                    *slot = dpi as u16;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    }
    if body.get("rate").is_some() || body.get("sleep").is_some() || body.get("debounce").is_some() || body.get("profile").is_some() {
        v3::edit_common(mouse, |cfg| {
            if let Some(hz) = body.get("rate").and_then(|v| v.as_u64()) {
                if let Some(i) = L7_RATES.iter().position(|r| *r == hz as u32) {
                    cfg.usb_rate = i as u8;
                    cfg.wireless_rate = i as u8;
                }
            }
            if let Some(minutes) = body.get("sleep").and_then(|v| v.as_u64()) {
                cfg.sleep_min = minutes as u8;
                cfg.sleep_disabled = minutes == 0;
            }
            if let Some(ms) = body.get("debounce").and_then(|v| v.as_u64()) {
                cfg.left_debounce_ms = ms as u8;
                cfg.right_debounce_ms = ms as u8;
            }
            if let Some(slot) = body.get("profile").and_then(|v| v.as_u64()) {
                cfg.profile_index = slot as u8;
            }
        })
        .map_err(|e| e.to_string())?;
    }
    if let Some(slot) = body.get("profile").and_then(|v| v.as_u64()) {
        v3::set_profile(&mouse.dev, slot as u8).map_err(|e| e.to_string())?;
    }
    Ok(())
}
