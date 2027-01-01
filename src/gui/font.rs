//! Glyphs from the system, one at a time. Never a full font atlas and never a
//! whole CJK face in memory.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const CACHE_CAP: usize = 400;

#[derive(Clone)]
pub struct Glyph {
    pub w: i32,
    pub h: i32,
    pub advance: i32,
    pub left: i32,
    pub top: i32,
    pub alpha: Vec<u8>,
}

pub struct Fonts {
    cache: HashMap<(u32, u8, u8), Glyph>,
    face: Option<Face>,
    #[cfg(windows)]
    gdi: Option<Gdi>,
}

impl Fonts {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            face: Face::system(),
            #[cfg(windows)]
            gdi: Gdi::new(),
        }
    }

    pub fn width(&mut self, size: u8, text: &str) -> i32 {
        text.chars().map(|c| self.glyph(c, size).advance).sum()
    }

    pub fn glyph(&mut self, ch: char, size: u8) -> Glyph {
        let size = size.max(8);
        let key = (ch as u32, size, 0);
        if let Some(g) = self.cache.get(&key) {
            return g.clone();
        }
        let g = self.raster(ch, size);
        if self.cache.len() >= CACHE_CAP {
            self.cache.clear();
        }
        self.cache.insert(key, g.clone());
        g
    }

    fn raster(&mut self, ch: char, size: u8) -> Glyph {
        #[cfg(windows)]
        if let Some(gdi) = self.gdi.as_mut() {
            if let Some(g) = gdi.glyph(ch, size) {
                return g;
            }
        }
        if let Some(face) = self.face.as_mut() {
            if let Some(g) = face.glyph(ch, size) {
                return g;
            }
        }
        bitmap(ch, size)
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

fn bitmap(ch: char, size: u8) -> Glyph {
    let scale = (size as i32 / 8).max(1);
    let rows = ascii_rows(ch);
    let w = 5 * scale;
    let h = 7 * scale;
    let mut alpha = vec![0u8; (w * h) as usize];
    for (y, row) in rows.iter().enumerate() {
        for x in 0..5 {
            if row & (1 << (4 - x)) != 0 {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (y as i32 * scale + dy) * w + x * scale + dx;
                        alpha[px as usize] = 230;
                    }
                }
            }
        }
    }
    Glyph { w, h, advance: 6 * scale, left: 0, top: 7 * scale, alpha }
}

fn ascii_rows(ch: char) -> [u8; 7] {
    const SPACE: [u8; 7] = [0; 7];
    let c = ch as u32;
    if !(32..127).contains(&c) {
        return [0x1F, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x1F];
    }
    GLYPHS[(c - 32) as usize]
}

// 5-bit rows, ASCII 32..126. Enough to stay readable if the system face fails.
const GLYPHS: [[u8; 7]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], // space
    [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04], // !
    [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00], // "
    [0x0A, 0x1F, 0x0A, 0x0A, 0x1F, 0x0A, 0x00], // #
    [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04], // $
    [0x19, 0x1A, 0x02, 0x04, 0x08, 0x0B, 0x13], // %
    [0x08, 0x14, 0x14, 0x08, 0x15, 0x12, 0x0D], // &
    [0x04, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00], // '
    [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02], // (
    [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08], // )
    [0x00, 0x04, 0x15, 0x0E, 0x15, 0x04, 0x00], // *
    [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00], // +
    [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08], // ,
    [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00], // -
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04], // .
    [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10], // /
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E], // 1
    [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F], // 2
    [0x1F, 0x01, 0x02, 0x06, 0x01, 0x11, 0x0E], // 3
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02], // 4
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E], // 5
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E], // 6
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08], // 7
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E], // 8
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C], // 9
    [0x00, 0x04, 0x00, 0x00, 0x04, 0x00, 0x00], // :
    [0x00, 0x04, 0x00, 0x00, 0x04, 0x04, 0x08], // ;
    [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02], // <
    [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00], // =
    [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08], // >
    [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04], // ?
    [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E], // @
    [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // A
    [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E], // B
    [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E], // C
    [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E], // D
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F], // E
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10], // F
    [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F], // G
    [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // H
    [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E], // I
    [0x01, 0x01, 0x01, 0x01, 0x11, 0x11, 0x0E], // J
    [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11], // K
    [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F], // L
    [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11], // M
    [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11], // N
    [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], // O
    [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10], // P
    [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D], // Q
    [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11], // R
    [0x0E, 0x11, 0x10, 0x0E, 0x01, 0x11, 0x0E], // S
    [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04], // T
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], // U
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04], // V
    [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11], // W
    [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11], // X
    [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04], // Y
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F], // Z
    [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E], // [
    [0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01], // \
    [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E], // ]
    [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00], // ^
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F], // _
    [0x08, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00], // `
    [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F], // a
    [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E], // b
    [0x00, 0x00, 0x0E, 0x10, 0x10, 0x11, 0x0E], // c
    [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F], // d
    [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E], // e
    [0x06, 0x08, 0x08, 0x1C, 0x08, 0x08, 0x08], // f
    [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x0E], // g
    [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11], // h
    [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E], // i
    [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C], // j
    [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12], // k
    [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E], // l
    [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11], // m
    [0x00, 0x00, 0x1E, 0x11, 0x11, 0x11, 0x11], // n
    [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E], // o
    [0x00, 0x00, 0x1E, 0x11, 0x1E, 0x10, 0x10], // p
    [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x01], // q
    [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10], // r
    [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E], // s
    [0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06], // t
    [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D], // u
    [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04], // v
    [0x00, 0x00, 0x11, 0x11, 0x15, 0x15, 0x0A], // w
    [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11], // x
    [0x00, 0x00, 0x11, 0x11, 0x0F, 0x01, 0x0E], // y
    [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F], // z
    [0x02, 0x04, 0x04, 0x08, 0x04, 0x04, 0x02], // {
    [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04], // |
    [0x08, 0x04, 0x04, 0x02, 0x04, 0x04, 0x08], // }
    [0x00, 0x00, 0x08, 0x15, 0x02, 0x00, 0x00], // ~
];

struct Face {
    file: File,
    glyf: u32,
    loca: u32,
    loca_long: bool,
    units: f32,
    cmap: Cmap,
    advance: Vec<u16>,
    lsb: Vec<i16>,
}

enum Cmap {
    Fmt4 {
        end: Vec<u16>,
        start: Vec<u16>,
        delta: Vec<i16>,
        offset: Vec<u16>,
        glyphs: Vec<u8>,
        glyph_base: usize,
    },
    Fmt12(Vec<(u32, u32, u32)>),
}

impl Face {
    fn system() -> Option<Self> {
        for path in font_paths() {
            if let Some(face) = Self::open(Path::new(path)) {
                return Some(face);
            }
        }
        None
    }

    fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let mut magic = [0u8; 4];
        file.read_exact(&mut magic).ok()?;
        let start = if &magic == b"ttcf" {
            file.seek(SeekFrom::Start(8)).ok()?;
            let n = read_u32(&mut file)?;
            let mut off = 0u32;
            for i in 0..n.min(8) {
                let o = read_u32(&mut file)?;
                if i == 0 {
                    off = o;
                }
                // Prefer the first face that actually has glyf. Checked below.
                let _ = o;
            }
            off
        } else {
            0
        };
        Self::at(&mut file, start).or_else(|| {
            if &magic != b"ttcf" {
                return None;
            }
            // Try later faces if the first is CFF.
            if file.seek(SeekFrom::Start(8)).is_err() {
                return None;
            }
            let n = read_u32(&mut file)?;
            let mut offsets = Vec::new();
            for _ in 0..n.min(8) {
                offsets.push(read_u32(&mut file)?);
            }
            offsets.into_iter().skip(1).find_map(|off| Self::at(&mut file, off))
        })
    }

    fn at(file: &mut File, start: u32) -> Option<Self> {
        file.seek(SeekFrom::Start(start as u64)).ok()?;
        let ver = read_u32(file)?;
        if ver == 0x4F54_544F {
            return None;
        }
        let ntables = read_u16(file)?;
        let _ = read_u16(file);
        let _ = read_u16(file);
        let _ = read_u16(file);
        let mut tables = HashMap::new();
        for _ in 0..ntables {
            let mut tag = [0u8; 4];
            file.read_exact(&mut tag).ok()?;
            let _sum = read_u32(file)?;
            let off = read_u32(file)?;
            let len = read_u32(file)?;
            tables.insert(tag, (off, len));
        }
        let (head, _) = *tables.get(b"head")?;
        let (maxp, _) = *tables.get(b"maxp")?;
        let (loca, _) = *tables.get(b"loca")?;
        let (glyf, _) = *tables.get(b"glyf")?;
        let (hhea, _) = *tables.get(b"hhea")?;
        let (hmtx, hmtx_len) = *tables.get(b"hmtx")?;
        let (cmap_off, _) = *tables.get(b"cmap")?;
        file.seek(SeekFrom::Start(head as u64 + 18)).ok()?;
        let units = read_u16(file)? as f32;
        file.seek(SeekFrom::Start(head as u64 + 50)).ok()?;
        let loca_long = read_i16(file)? != 0;
        file.seek(SeekFrom::Start(maxp as u64 + 4)).ok()?;
        let num_glyphs = read_u16(file)?;
        file.seek(SeekFrom::Start(hhea as u64 + 34)).ok()?;
        let nmetrics = read_u16(file)? as usize;
        file.seek(SeekFrom::Start(hmtx as u64)).ok()?;
        let mut raw = vec![0u8; hmtx_len as usize];
        file.read_exact(&mut raw).ok()?;
        let mut advance = Vec::with_capacity(num_glyphs as usize);
        let mut lsb = Vec::with_capacity(num_glyphs as usize);
        for i in 0..nmetrics.min(num_glyphs as usize) {
            let o = i * 4;
            if o + 4 > raw.len() {
                break;
            }
            advance.push(u16::from_be_bytes([raw[o], raw[o + 1]]));
            lsb.push(i16::from_be_bytes([raw[o + 2], raw[o + 3]]));
        }
        let last_adv = advance.last().copied().unwrap_or(units as u16);
        let last_lsb = lsb.last().copied().unwrap_or(0);
        while advance.len() < num_glyphs as usize {
            advance.push(last_adv);
            lsb.push(last_lsb);
        }
        let cmap = read_cmap(file, cmap_off)?;
        Some(Self { file: file.try_clone().ok()?, glyf, loca, loca_long, units, cmap, advance, lsb })
    }

    fn glyph(&mut self, ch: char, size: u8) -> Option<Glyph> {
        let id = self.cmap.map(ch as u32)?;
        let (off, len) = self.loca(id)?;
        let adv = self.advance.get(id as usize).copied().unwrap_or(self.units as u16);
        let scale = size as f32 / self.units;
        let advance = (adv as f32 * scale).round().max(1.0) as i32;
        if len == 0 {
            return Some(Glyph { w: 0, h: 0, advance, left: 0, top: 0, alpha: Vec::new() });
        }
        self.file.seek(SeekFrom::Start(self.glyf as u64 + off as u64)).ok()?;
        let mut raw = vec![0u8; len as usize];
        self.file.read_exact(&mut raw).ok()?;
        let outline = decode_glyph(&raw, &mut |gid| self.read_glyph(gid))?;
        Some(rasterize(&outline, scale, advance))
    }

    fn read_glyph(&mut self, id: u16) -> Option<Vec<u8>> {
        let (off, len) = self.loca(id)?;
        if len == 0 {
            return Some(Vec::new());
        }
        self.file.seek(SeekFrom::Start(self.glyf as u64 + off as u64)).ok()?;
        let mut raw = vec![0u8; len as usize];
        self.file.read_exact(&mut raw).ok()?;
        Some(raw)
    }

    fn loca(&mut self, id: u16) -> Option<(u32, u32)> {
        let i = id as u64;
        if self.loca_long {
            self.file.seek(SeekFrom::Start(self.loca as u64 + i * 4)).ok()?;
            let a = read_u32(&mut self.file)?;
            let b = read_u32(&mut self.file)?;
            Some((a, b.saturating_sub(a)))
        } else {
            self.file.seek(SeekFrom::Start(self.loca as u64 + i * 2)).ok()?;
            let a = read_u16(&mut self.file)? as u32 * 2;
            let b = read_u16(&mut self.file)? as u32 * 2;
            Some((a, b.saturating_sub(a)))
        }
    }
}

impl Cmap {
    fn map(&self, cp: u32) -> Option<u16> {
        match self {
            Cmap::Fmt12(groups) => {
                let i = groups.partition_point(|g| g.1 < cp);
                let (s, e, g) = *groups.get(i)?;
                if cp >= s && cp <= e {
                    Some((g + cp - s) as u16)
                } else {
                    None
                }
            }
            Cmap::Fmt4 { end, start, delta, offset, glyphs, glyph_base } => {
                let cp16 = u16::try_from(cp).ok()?;
                let i = end.partition_point(|e| *e < cp16);
                if i >= start.len() || cp16 < start[i] {
                    return None;
                }
                if offset[i] == 0 {
                    Some((cp16 as i32 + delta[i] as i32) as u16)
                } else {
                    let pos = glyph_base + offset[i] as usize + (cp16 - start[i]) as usize * 2 + i * 2;
                    // offset is from the idRangeOffset word itself. glyph_base is the
                    // file position of the first idRangeOffset, stored as an index into `glyphs`
                    // which begins at the first idRangeOffset.
                    let rel = (i * 2) + offset[i] as usize + (cp16 - start[i]) as usize * 2;
                    if rel + 1 >= glyphs.len() {
                        let _ = pos;
                        return None;
                    }
                    let id = u16::from_be_bytes([glyphs[rel], glyphs[rel + 1]]);
                    if id == 0 {
                        None
                    } else {
                        Some((id as i32 + delta[i] as i32) as u16)
                    }
                }
            }
        }
    }
}

fn read_cmap(file: &mut File, off: u32) -> Option<Cmap> {
    file.seek(SeekFrom::Start(off as u64)).ok()?;
    let _ver = read_u16(file)?;
    let n = read_u16(file)? as usize;
    let mut best: Option<(u16, u32)> = None;
    for _ in 0..n {
        let plat = read_u16(file)?;
        let enc = read_u16(file)?;
        let sub = read_u32(file)?;
        let score = match (plat, enc) {
            (3, 10) | (0, 4) => 3,
            (3, 1) | (0, 3) => 2,
            (1, 0) => 1,
            _ => 0,
        };
        if score > 0 && best.map(|(s, _)| score > s).unwrap_or(true) {
            best = Some((score, sub));
        }
    }
    let (_, sub) = best?;
    file.seek(SeekFrom::Start(off as u64 + sub as u64)).ok()?;
    let fmt = read_u16(file)?;
    if fmt == 12 {
        let _ = read_u16(file);
        let _len = read_u32(file)?;
        let _lang = read_u32(file)?;
        let ng = read_u32(file)? as usize;
        let mut groups = Vec::with_capacity(ng.min(8192));
        for _ in 0..ng.min(8192) {
            groups.push((read_u32(file)?, read_u32(file)?, read_u32(file)?));
        }
        return Some(Cmap::Fmt12(groups));
    }
    if fmt != 4 {
        return None;
    }
    let length = read_u16(file)? as usize;
    let _lang = read_u16(file)?;
    let segs = (read_u16(file)? / 2) as usize;
    let _ = read_u16(file);
    let _ = read_u16(file);
    let _ = read_u16(file);
    let mut end = vec![0u16; segs];
    for e in &mut end {
        *e = read_u16(file)?;
    }
    let _ = read_u16(file);
    let mut start = vec![0u16; segs];
    for s in &mut start {
        *s = read_u16(file)?;
    }
    let mut delta = vec![0i16; segs];
    for d in &mut delta {
        *d = read_i16(file)?;
    }
    let header = 14 + segs * 6 + 2;
    let rest = length.saturating_sub(header + segs * 2);
    let mut glyphs = vec![0u8; segs * 2 + rest];
    file.read_exact(&mut glyphs).ok()?;
    Some(Cmap::Fmt4 { end, start, delta, offset: {
        let mut offset = vec![0u16; segs];
        for (i, o) in offset.iter_mut().enumerate() {
            *o = u16::from_be_bytes([glyphs[i * 2], glyphs[i * 2 + 1]]);
        }
        offset
    }, glyphs, glyph_base: 0 })
}

#[derive(Clone)]
struct Pt {
    x: f32,
    y: f32,
    on: bool,
}

fn decode_glyph(raw: &[u8], load: &mut dyn FnMut(u16) -> Option<Vec<u8>>) -> Option<Vec<Vec<Pt>>> {
    decode_glyph_depth(raw, load, 0)
}

fn decode_glyph_depth(raw: &[u8], load: &mut dyn FnMut(u16) -> Option<Vec<u8>>, depth: u8) -> Option<Vec<Vec<Pt>>> {
    if raw.len() < 10 || depth > 4 {
        return Some(Vec::new());
    }
    let contours = i16::from_be_bytes([raw[0], raw[1]]);
    if contours < 0 {
        return decode_composite(raw, load, depth);
    }
    let mut p = 10;
    let ncont = contours as usize;
    if p + ncont * 2 > raw.len() {
        return None;
    }
    let mut ends = Vec::with_capacity(ncont);
    for _ in 0..ncont {
        ends.push(u16::from_be_bytes([raw[p], raw[p + 1]]) as usize);
        p += 2;
    }
    let npts = ends.last().copied().unwrap_or(0) + 1;
    let ilen = u16::from_be_bytes([raw[p], raw[p + 1]]) as usize;
    p += 2 + ilen;
    let mut flags = Vec::with_capacity(npts);
    while flags.len() < npts {
        let f = *raw.get(p)?;
        p += 1;
        let rep = if f & 8 != 0 {
            let n = *raw.get(p)? as usize;
            p += 1;
            n
        } else {
            0
        };
        flags.push(f);
        for _ in 0..rep {
            flags.push(f);
        }
    }
    let mut xs = vec![0i32; npts];
    let mut x = 0i32;
    for i in 0..npts {
        let f = flags[i];
        if f & 2 != 0 {
            let d = *raw.get(p)? as i32;
            p += 1;
            x += if f & 16 != 0 { d } else { -d };
        } else if f & 16 == 0 {
            x += i16::from_be_bytes([*raw.get(p)?, *raw.get(p + 1)?]) as i32;
            p += 2;
        }
        xs[i] = x;
    }
    let mut ys = vec![0i32; npts];
    let mut y = 0i32;
    for i in 0..npts {
        let f = flags[i];
        if f & 4 != 0 {
            let d = *raw.get(p)? as i32;
            p += 1;
            y += if f & 32 != 0 { d } else { -d };
        } else if f & 32 == 0 {
            y += i16::from_be_bytes([*raw.get(p)?, *raw.get(p + 1)?]) as i32;
            p += 2;
        }
        ys[i] = y;
    }
    let mut out = Vec::with_capacity(ncont);
    let mut start = 0;
    for end in ends {
        let mut c = Vec::new();
        for i in start..=end.min(npts - 1) {
            c.push(Pt { x: xs[i] as f32, y: ys[i] as f32, on: flags[i] & 1 != 0 });
        }
        if !c.is_empty() {
            out.push(c);
        }
        start = end + 1;
    }
    Some(out)
}

fn decode_composite(raw: &[u8], load: &mut dyn FnMut(u16) -> Option<Vec<u8>>, depth: u8) -> Option<Vec<Vec<Pt>>> {
    let mut p = 10;
    let mut out = Vec::new();
    loop {
        if p + 4 > raw.len() {
            break;
        }
        let flags = u16::from_be_bytes([raw[p], raw[p + 1]]);
        let gid = u16::from_be_bytes([raw[p + 2], raw[p + 3]]);
        p += 4;
        let (dx, dy) = if flags & 1 != 0 {
            if p + 4 > raw.len() {
                break;
            }
            let dx = i16::from_be_bytes([raw[p], raw[p + 1]]) as f32;
            let dy = i16::from_be_bytes([raw[p + 2], raw[p + 3]]) as f32;
            p += 4;
            (dx, dy)
        } else {
            if p + 2 > raw.len() {
                break;
            }
            let dx = raw[p] as i8 as f32;
            let dy = raw[p + 1] as i8 as f32;
            p += 2;
            (dx, dy)
        };
        if flags & 8 != 0 {
            p += 2;
        } else if flags & 64 != 0 {
            p += 4;
        } else if flags & 128 != 0 {
            p += 8;
        }
        if flags & 2 != 0 {
            if let Some(child) = load(gid) {
                if let Some(parts) = decode_glyph_depth(&child, load, depth + 1) {
                    for mut c in parts {
                        for pt in &mut c {
                            pt.x += dx;
                            pt.y += dy;
                        }
                        out.push(c);
                    }
                }
            }
        }
        if flags & 32 == 0 {
            break;
        }
    }
    Some(out)
}

fn rasterize(contours: &[Vec<Pt>], scale: f32, advance: i32) -> Glyph {
    let mut lines: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut minx = f32::MAX;
    let mut miny = f32::MAX;
    let mut maxx = f32::MIN;
    let mut maxy = f32::MIN;
    for c in contours {
        if c.is_empty() {
            continue;
        }
        let mut pts = c.clone();
        if !pts.iter().any(|p| p.on) {
            continue;
        }
        while !pts[0].on {
            let first = pts.remove(0);
            pts.push(first);
        }
        let n = pts.len();
        let mut i = 0;
        while i < n {
            let a = &pts[i];
            let b = &pts[(i + 1) % n];
            if b.on {
                lines.push((a.x, a.y, b.x, b.y));
                i += 1;
            } else {
                let cpt = &pts[(i + 2) % n];
                let (ex, ey) = if cpt.on { (cpt.x, cpt.y) } else { ((b.x + cpt.x) / 2.0, (b.y + cpt.y) / 2.0) };
                flatten(a.x, a.y, b.x, b.y, ex, ey, &mut lines);
                i += if cpt.on { 2 } else { 1 };
            }
        }
    }
    for (x0, y0, x1, y1) in &lines {
        minx = minx.min(x0.min(*x1));
        miny = miny.min(y0.min(*y1));
        maxx = maxx.max(x0.max(*x1));
        maxy = maxy.max(y0.max(*y1));
    }
    if lines.is_empty() || !minx.is_finite() {
        return Glyph { w: 0, h: 0, advance, left: 0, top: 0, alpha: Vec::new() };
    }
    let left = (minx * scale).floor() as i32;
    let top = (maxy * scale).ceil() as i32;
    let w = ((maxx - minx) * scale).ceil() as i32 + 1;
    let h = ((maxy - miny) * scale).ceil() as i32 + 1;
    if w <= 0 || h <= 0 || w > 256 || h > 256 {
        return Glyph { w: 0, h: 0, advance, left, top, alpha: Vec::new() };
    }
    let mut cover = vec![0i32; (w * h) as usize];
    for (x0, y0, x1, y1) in &lines {
        let sx = x0 * scale - left as f32;
        let sy = top as f32 - y0 * scale;
        let ex = x1 * scale - left as f32;
        let ey = top as f32 - y1 * scale;
        stroke(&mut cover, w, h, sx, sy, ex, ey);
    }
    let alpha = cover.into_iter().map(|v| v.clamp(0, 255) as u8).collect();
    Glyph { w, h, advance, left, top, alpha }
}

fn flatten(x0: f32, y0: f32, cx: f32, cy: f32, x1: f32, y1: f32, out: &mut Vec<(f32, f32, f32, f32)>) {
    let mut px = x0;
    let mut py = y0;
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        let u = 1.0 - t;
        let x = u * u * x0 + 2.0 * u * t * cx + t * t * x1;
        let y = u * u * y0 + 2.0 * u * t * cy + t * t * y1;
        out.push((px, py, x, y));
        px = x;
        py = y;
    }
}

fn stroke(cover: &mut [i32], w: i32, h: i32, x0: f32, y0: f32, x1: f32, y1: f32) {
    let steps = ((x1 - x0).abs().max((y1 - y0).abs()) as i32).max(1);
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let x = x0 + (x1 - x0) * t;
        let y = y0 + (y1 - y0) * t;
        let ix = x.floor() as i32;
        let iy = y.floor() as i32;
        if ix >= 0 && iy >= 0 && ix < w && iy < h {
            let i = (iy * w + ix) as usize;
            cover[i] = cover[i].saturating_add(220);
        }
    }
}

fn font_paths() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\arial.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/Library/Fonts/Arial Unicode.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/STHeiti Medium.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ]
    }
}

fn read_u16(file: &mut File) -> Option<u16> {
    let mut b = [0u8; 2];
    file.read_exact(&mut b).ok()?;
    Some(u16::from_be_bytes(b))
}
fn read_i16(file: &mut File) -> Option<i16> {
    read_u16(file).map(|v| v as i16)
}
fn read_u32(file: &mut File) -> Option<u32> {
    let mut b = [0u8; 4];
    file.read_exact(&mut b).ok()?;
    Some(u32::from_be_bytes(b))
}

#[cfg(windows)]
struct Gdi {
    hdc: isize,
    fonts: HashMap<u8, isize>,
    cjk: isize,
}

#[cfg(windows)]
impl Gdi {
    fn new() -> Option<Self> {
        use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
        unsafe {
            let hdc = CreateCompatibleDC(std::ptr::null_mut());
            if hdc.is_null() {
                return None;
            }
            let cjk = create_font("Microsoft YaHei UI", 16);
            Some(Self { hdc: hdc as isize, fonts: HashMap::new(), cjk: cjk as isize })
        }
    }

    fn font(&mut self, size: u8) -> isize {
        if let Some(h) = self.fonts.get(&size) {
            return *h;
        }
        let h = create_font("Segoe UI", size as i32) as isize;
        self.fonts.insert(size, h);
        h
    }

    fn glyph(&mut self, ch: char, size: u8) -> Option<Glyph> {
        use windows_sys::Win32::Graphics::Gdi::{GetGlyphOutlineW, SelectObject, GGO_GRAY8_BITMAP, MAT2};
        let font = self.font(size);
        if font == 0 {
            return None;
        }
        unsafe {
            let hdc = self.hdc as *mut core::ffi::c_void;
            SelectObject(hdc, font as *mut core::ffi::c_void);
            let mut gm = std::mem::zeroed();
            let mat = MAT2 {
                eM11: fixed(1),
                eM12: fixed(0),
                eM21: fixed(0),
                eM22: fixed(1),
            };
            let n = GetGlyphOutlineW(hdc, ch as u32, GGO_GRAY8_BITMAP, &mut gm, 0, std::ptr::null_mut(), &mat);
            if n == u32::MAX || n == 0 && gm.gmCellIncX == 0 {
                if self.cjk != 0 && (ch as u32) > 0x2E7F {
                    SelectObject(hdc, self.cjk as *mut core::ffi::c_void);
                } else if n == u32::MAX {
                    return None;
                }
            }
            let n = GetGlyphOutlineW(hdc, ch as u32, GGO_GRAY8_BITMAP, &mut gm, 0, std::ptr::null_mut(), &mat);
            if n == u32::MAX {
                return None;
            }
            let advance = gm.gmCellIncX as i32;
            if n == 0 {
                return Some(Glyph { w: 0, h: 0, advance, left: 0, top: 0, alpha: Vec::new() });
            }
            let mut buf = vec![0u8; n as usize];
            let n2 = GetGlyphOutlineW(hdc, ch as u32, GGO_GRAY8_BITMAP, &mut gm, n, buf.as_mut_ptr().cast(), &mat);
            if n2 == u32::MAX {
                return None;
            }
            let w = gm.gmBlackBoxX as i32;
            let h = gm.gmBlackBoxY as i32;
            let stride = ((w + 3) & !3) as usize;
            let mut alpha = vec![0u8; (w * h).max(0) as usize];
            for y in 0..h {
                for x in 0..w {
                    let src = y as usize * stride + x as usize;
                    if src < buf.len() {
                        alpha[(y * w + x) as usize] = ((buf[src] as u16 * 255) / 64).min(255) as u8;
                    }
                }
            }
            Some(Glyph {
                w,
                h,
                advance,
                left: gm.gmptGlyphOrigin.x,
                top: gm.gmptGlyphOrigin.y,
                alpha,
            })
        }
    }
}

#[cfg(windows)]
fn fixed(v: i16) -> windows_sys::Win32::Graphics::Gdi::FIXED {
    windows_sys::Win32::Graphics::Gdi::FIXED { value: v, fract: 0 }
}

#[cfg(windows)]
fn create_font(name: &str, height: i32) -> *mut core::ffi::c_void {
    use windows_sys::Win32::Graphics::Gdi::{CreateFontW, ANTIALIASED_QUALITY, DEFAULT_CHARSET, FW_NORMAL, OUT_DEFAULT_PRECIS};
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    wide.push(0);
    unsafe {
        CreateFontW(-height, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32, 0, wide.as_ptr()) as *mut core::ffi::c_void
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_face_draws_a_latin_glyph() {
        let path = if cfg!(windows) {
            Path::new(r"C:\Windows\Fonts\segoeui.ttf")
        } else {
            Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")
        };
        if !path.exists() {
            return;
        }
        let mut face = Face::open(path).expect("open face");
        let g = face.glyph('A', 18).expect("glyph");
        assert!(g.advance > 0, "advance");
        assert!(g.alpha.iter().any(|&p| p > 0), "ink");
    }
}
