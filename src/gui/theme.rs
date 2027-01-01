//! Black and white appearance. Widgets call these each frame so one toggle
//! restyles the whole window.

use eframe::egui::{self, Color32, Stroke};
use std::sync::atomic::{AtomicBool, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

pub fn bg() -> Color32 {
    if is_light() {
        Color32::from_rgb(0xF3, 0xF4, 0xF6)
    } else {
        Color32::from_rgb(0x10, 0x10, 0x12)
    }
}

pub fn card_bg() -> Color32 {
    if is_light() {
        Color32::WHITE
    } else {
        Color32::from_rgb(0x1A, 0x1A, 0x1E)
    }
}

pub fn chip_fill() -> Color32 {
    if is_light() {
        Color32::from_rgb(0xF7, 0xF7, 0xF8)
    } else {
        Color32::from_rgb(0x24, 0x24, 0x28)
    }
}

pub fn line() -> Color32 {
    if is_light() {
        Color32::from_rgb(0xE2, 0xE3, 0xE6)
    } else {
        Color32::from_rgb(0x32, 0x32, 0x38)
    }
}

pub fn ink() -> Color32 {
    if is_light() {
        Color32::from_rgb(0x14, 0x14, 0x16)
    } else {
        Color32::from_rgb(0xF4, 0xF4, 0xF5)
    }
}

pub fn muted() -> Color32 {
    if is_light() {
        Color32::from_rgb(0x6B, 0x6E, 0x76)
    } else {
        Color32::from_rgb(0x9B, 0x9E, 0xA6)
    }
}

/// Selected controls are black on light, white on dark. No accent color.
pub fn accent() -> Color32 {
    ink()
}

pub fn on_accent() -> Color32 {
    if is_light() {
        Color32::WHITE
    } else {
        Color32::from_rgb(0x10, 0x10, 0x12)
    }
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
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, muted());
    visuals.handle_shape = egui::style::HandleShape::Circle;
    ctx.set_visuals(visuals);
}
