//! Software frame. One buffer, redrawn only when something changed.

use super::font::Fonts;

pub struct Paint<'a> {
    pub px: &'a mut [u32],
    pub stride: i32,
    pub height: i32,
    pub scale: f32,
    pub dark: bool,
    pub fonts: &'a mut Fonts,
    pub hits: Vec<Hit>,
}

#[derive(Clone)]
pub struct Hit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub id: String,
}

impl Paint<'_> {
    pub fn logical_w(&self) -> f32 {
        self.stride as f32 / self.scale
    }
    pub fn logical_h(&self) -> f32 {
        self.height as f32 / self.scale
    }

    pub fn clear(&mut self, color: u32) {
        self.px.fill(color);
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let (x0, y0, x1, y1) = self.box_px(x, y, w, h);
        for y in y0..y1 {
            let row = y * self.stride;
            for x in x0..x1 {
                self.px[(row + x) as usize] = color;
            }
        }
    }

    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        self.rect(x + r, y, w - r * 2.0, h, color);
        self.rect(x, y + r, w, h - r * 2.0, color);
        self.disc(x + r, y + r, r, color);
        self.disc(x + w - r, y + r, r, color);
        self.disc(x + r, y + h - r, r, color);
        self.disc(x + w - r, y + h - r, r, color);
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        let (x0, y0, x1, y1) = self.box_px(cx - r, cy - r, r * 2.0, r * 2.0);
        let s = self.scale;
        for y in y0..y1 {
            let ly = (y as f32 + 0.5) / s;
            let row = y * self.stride;
            for x in x0..x1 {
                let lx = (x as f32 + 0.5) / s;
                let dx = lx - cx;
                let dy = ly - cy;
                if dx * dx + dy * dy <= r * r {
                    self.px[(row + x) as usize] = color;
                }
            }
        }
    }

    pub fn text(&mut self, x: f32, y: f32, size: f32, color: u32, s: &str) -> f32 {
        let px = (size * self.scale).round().clamp(8.0, 48.0) as u8;
        let baseline = ((y + size * 0.82) * self.scale) as i32;
        let mut pen = (x * self.scale) as i32;
        for ch in s.chars() {
            let g = self.fonts.glyph(ch, px);
            let dx = pen + g.left;
            let dy = baseline - g.top;
            self.blit(&g.alpha, g.w, g.h, dx, dy, color);
            pen += g.advance;
        }
        (pen as f32 - x * self.scale) / self.scale
    }

    pub fn text_width(&mut self, size: f32, s: &str) -> f32 {
        let px = (size * self.scale).round().clamp(8.0, 48.0) as u8;
        self.fonts.width(px, s) as f32 / self.scale
    }

    fn blit(&mut self, alpha: &[u8], w: i32, h: i32, dx: i32, dy: i32, color: u32) {
        let sr = (color >> 16) & 0xff;
        let sg = (color >> 8) & 0xff;
        let sb = color & 0xff;
        for y in 0..h {
            let py = dy + y;
            if py < 0 || py >= self.height {
                continue;
            }
            let row = py * self.stride;
            for x in 0..w {
                let px = dx + x;
                if px < 0 || px >= self.stride {
                    continue;
                }
                let a = alpha[(y * w + x) as usize] as u32;
                if a == 0 {
                    continue;
                }
                let i = (row + px) as usize;
                let dst = self.px[i];
                let dr = (dst >> 16) & 0xff;
                let dg = (dst >> 8) & 0xff;
                let db = dst & 0xff;
                let r = (sr * a + dr * (255 - a)) / 255;
                let g = (sg * a + dg * (255 - a)) / 255;
                let b = (sb * a + db * (255 - a)) / 255;
                self.px[i] = (r << 16) | (g << 8) | b;
            }
        }
    }

    pub fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, id: impl Into<String>) {
        self.hits.push(Hit { x, y, w, h, id: id.into() });
    }

    fn box_px(&self, x: f32, y: f32, w: f32, h: f32) -> (i32, i32, i32, i32) {
        let s = self.scale;
        let x0 = (x * s).floor().max(0.0) as i32;
        let y0 = (y * s).floor().max(0.0) as i32;
        let x1 = ((x + w) * s).ceil().min(self.stride as f32) as i32;
        let y1 = ((y + h) * s).ceil().min(self.height as f32) as i32;
        (x0, y0, x1.max(x0), y1.max(y0))
    }
}

pub fn pack(r: u32, g: u32, b: u32) -> u32 {
    (r << 16) | (g << 8) | b
}

pub struct Theme {
    pub bg: u32,
    pub side: u32,
    pub card: u32,
    pub line: u32,
    pub ink: u32,
    pub muted: u32,
    pub good: u32,
    pub warn: u32,
    pub bad: u32,
    pub chip: u32,
    pub chip_on: u32,
    pub chip_ink: u32,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                bg: pack(11, 12, 14),
                side: pack(16, 17, 20),
                card: pack(23, 24, 28),
                line: pack(44, 46, 52),
                ink: pack(244, 244, 245),
                muted: pack(139, 142, 152),
                good: pack(61, 220, 151),
                warn: pack(224, 161, 74),
                bad: pack(232, 93, 76),
                chip: pack(32, 34, 40),
                chip_on: pack(244, 244, 245),
                chip_ink: pack(16, 17, 20),
            }
        } else {
            Self {
                bg: pack(244, 245, 247),
                side: pack(255, 255, 255),
                card: pack(255, 255, 255),
                line: pack(226, 227, 231),
                ink: pack(18, 19, 22),
                muted: pack(106, 109, 118),
                good: pack(14, 138, 85),
                warn: pack(176, 112, 22),
                bad: pack(190, 58, 48),
                chip: pack(236, 237, 241),
                chip_on: pack(18, 19, 22),
                chip_ink: pack(255, 255, 255),
            }
        }
    }
}
