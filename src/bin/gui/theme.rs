//! Appearance. Colors are functions so every existing widget follows the mode
//! without a second copy of the layout.

use eframe::egui::{self, Color32, Pos2, Stroke, Vec2};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(true);
static SHAPE: AtomicU8 = AtomicU8::new(0);

pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

pub fn set_shape(shape: u8) {
    SHAPE.store(shape.min(2), Ordering::Relaxed);
}

pub fn shape() -> u8 {
    SHAPE.load(Ordering::Relaxed)
}

pub fn shape_name(shape: u8) -> &'static str {
    match shape {
        1 => "Compact",
        2 => "Ergo",
        _ => "L7",
    }
}

pub fn bg() -> Color32 {
    if is_light() {
        Color32::from_rgb(0xF2, 0xF3, 0xF5)
    } else {
        Color32::from_rgb(0x10, 0x11, 0x14)
    }
}
pub fn card_bg() -> Color32 {
    if is_light() {
        Color32::WHITE
    } else {
        Color32::from_rgb(0x1A, 0x1C, 0x21)
    }
}
pub fn chip_fill() -> Color32 {
    if is_light() {
        Color32::from_rgb(0xF6, 0xF7, 0xF8)
    } else {
        Color32::from_rgb(0x24, 0x27, 0x2D)
    }
}
pub fn line() -> Color32 {
    if is_light() {
        Color32::from_rgb(0xE4, 0xE6, 0xEA)
    } else {
        Color32::from_rgb(0x32, 0x36, 0x3E)
    }
}
pub fn ink() -> Color32 {
    if is_light() {
        Color32::from_rgb(0x16, 0x17, 0x1A)
    } else {
        Color32::from_rgb(0xF4, 0xF5, 0xF7)
    }
}
pub fn muted() -> Color32 {
    if is_light() {
        Color32::from_rgb(0x6B, 0x70, 0x78)
    } else {
        Color32::from_rgb(0x9A, 0xA1, 0xAB)
    }
}
pub fn accent() -> Color32 {
    ink()
}
pub fn on_accent() -> Color32 {
    bg()
}
pub fn hot() -> Color32 {
    ink()
}
pub fn bad() -> Color32 {
    Color32::from_rgb(0xDC, 0x4C, 0x4C)
}
pub fn good() -> Color32 {
    Color32::from_rgb(0x1F, 0x9D, 0x55)
}

pub fn apply(ctx: &egui::Context) {
    let mut visuals = if is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = bg();
    visuals.window_fill = bg();
    visuals.extreme_bg_color = chip_fill();
    visuals.override_text_color = Some(ink());
    visuals.selection.bg_fill = accent();
    visuals.selection.stroke = Stroke::new(1.0, on_accent());
    visuals.widgets.inactive.bg_fill = chip_fill();
    visuals.widgets.hovered.bg_fill = line();
    visuals.widgets.active.bg_fill = accent();
    visuals.widgets.inactive.weak_bg_fill = chip_fill();
    visuals.widgets.hovered.weak_bg_fill = line();
    visuals.widgets.active.weak_bg_fill = accent();
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.5, ink());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, ink());
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, on_accent());
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line());
    visuals.handle_shape = egui::style::HandleShape::Circle;
    ctx.set_visuals(visuals);
}

/// Top-down mouse. No texture: three outlines, drawn each frame.
pub fn paint_mouse(painter: &egui::Painter, rect: egui::Rect) {
    let c = rect.center();
    let h = rect.height().min(rect.width() * 1.35);
    let w = h * match shape() {
        1 => 0.52,
        2 => 0.62,
        _ => 0.56,
    };
    let top = c.y - h * 0.48;
    let bot = c.y + h * 0.46;
    let lean = if shape() == 2 { w * 0.08 } else { 0.0 };
    let mut outline = Vec::with_capacity(28);
    for i in 0..14 {
        let t = i as f32 / 13.0;
        outline.push(body_point(c, top, bot, w, lean, t, -1.0));
    }
    for i in (0..14).rev() {
        let t = i as f32 / 13.0;
        outline.push(body_point(c, top, bot, w, lean, t, 1.0));
    }
    painter.add(egui::Shape::convex_polygon(
        outline,
        if is_light() {
            Color32::from_rgb(0x2A, 0x2C, 0x30)
        } else {
            Color32::from_rgb(0x3A, 0x3E, 0x46)
        },
        Stroke::NONE,
    ));
    let seam_top = Pos2::new(c.x + lean * 0.2, top + h * 0.08);
    let seam_bot = Pos2::new(c.x + lean * 0.2, top + h * 0.42);
    painter.line_segment(
        [seam_top, seam_bot],
        Stroke::new(1.2, Color32::from_white_alpha(40)),
    );
    let wheel = egui::Rect::from_center_size(
        Pos2::new(c.x + lean * 0.2, top + h * 0.22),
        Vec2::new(w * 0.12, h * 0.14),
    );
    painter.rect_filled(wheel, 3.0, Color32::from_rgb(0xC8, 0xCB, 0xD0));
    painter.circle_filled(
        Pos2::new(c.x + lean, c.y + h * 0.08),
        w * 0.06,
        Color32::from_white_alpha(28),
    );
}

fn body_point(c: Pos2, top: f32, bot: f32, w: f32, lean: f32, t: f32, side: f32) -> Pos2 {
    let y = top + (bot - top) * t;
    let belly = (1.0 - ((t - 0.58) / 0.62).powi(2)).max(0.05).sqrt();
    let nose = if t < 0.16 { (t / 0.16).sqrt() } else { 1.0 };
    let shoulder = if t > 0.82 {
        1.0 - (t - 0.82) / 0.18 * 0.35
    } else {
        1.0
    };
    let half = w * 0.5 * belly * nose * shoulder;
    Pos2::new(c.x + lean + side * half, y)
}
