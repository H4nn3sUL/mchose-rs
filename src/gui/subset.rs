//! Keep a few glyphs from a system CJK face. The full face is what made the
//! window sit at ~100 MB idle: egui holds every table it is given.

use std::collections::BTreeMap;

pub fn subset_file(path: &str, chars: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    let face = if bytes.starts_with(b"ttcf") {
        face_offset(&bytes, 0)?
    } else if bytes.len() > 12 {
        0
    } else {
        return None;
    };
    let out = subset_face(&bytes, face, chars)?;
    if out.len() > 512 * 1024 {
        return None;
    }
    Some(out)
}

fn face_offset(data: &[u8], index: u32) -> Option<usize> {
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
    Some(face)
}

struct Table {
    tag: [u8; 4],
    off: usize,
    len: usize,
}

fn directory(data: &[u8], face: usize) -> Option<Vec<Table>> {
    if face.checked_add(12)? > data.len() {
        return None;
    }
    let tables = be16(data, face + 4)? as usize;
    if tables == 0 || tables > 80 {
        return None;
    }
    let dir = face + 12;
    if dir.checked_add(tables * 16)? > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(tables);
    for i in 0..tables {
        let rec = dir + i * 16;
        let mut tag = [0u8; 4];
        tag.copy_from_slice(data.get(rec..rec + 4)?);
        let off = be32(data, rec + 8)? as usize;
        let len = be32(data, rec + 12)? as usize;
        if off.checked_add(len)? > data.len() || len > 32 * 1024 * 1024 {
            return None;
        }
        out.push(Table { tag, off, len });
    }
    Some(out)
}

fn table<'a>(data: &'a [u8], tables: &[Table], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let t = tables.iter().find(|t| &t.tag == tag)?;
    data.get(t.off..t.off + t.len)
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn subset_face(data: &[u8], face: usize, chars: &str) -> Option<Vec<u8>> {
    let tables = directory(data, face)?;
    if table(data, &tables, b"CFF ") .is_some() || table(data, &tables, b"glyf").is_none() {
        return None;
    }
    let head = table(data, &tables, b"head")?;
    let hhea = table(data, &tables, b"hhea")?;
    let maxp = table(data, &tables, b"maxp")?;
    let loca = table(data, &tables, b"loca")?;
    let glyf = table(data, &tables, b"glyf")?;
    let hmtx = table(data, &tables, b"hmtx")?;
    let cmap = table(data, &tables, b"cmap")?;
    if head.len() < 54 || hhea.len() < 36 || maxp.len() < 6 {
        return None;
    }
    let num_glyphs = be16(maxp, 4)? as usize;
    let loc_fmt = be16(head, 50)?;
    let n_metrics = be16(hhea, 34)? as usize;
    if num_glyphs == 0 || num_glyphs > 65535 {
        return None;
    }

    let mut wanted: Vec<u32> = chars.chars().filter(|c| *c as u32 > 127).map(|c| c as u32).collect();
    wanted.sort_unstable();
    wanted.dedup();

    let mut old_ids = vec![0u16];
    for cp in &wanted {
        if let Some(id) = cmap_glyph(cmap, *cp) {
            if id != 0 {
                collect_glyph(glyf, loca, loc_fmt, num_glyphs, id, &mut old_ids)?;
            }
        }
    }
    if old_ids.len() > 2048 {
        return None;
    }
    let mut map = BTreeMap::new();
    for (new_id, old_id) in old_ids.iter().enumerate() {
        map.insert(*old_id, new_id as u16);
    }

    let mut new_glyf = Vec::new();
    let mut loca_off = Vec::with_capacity(old_ids.len() + 1);
    for old_id in &old_ids {
        loca_off.push(new_glyf.len() as u32);
        let slice = glyph_slice(glyf, loca, loc_fmt, num_glyphs, *old_id)?;
        let rewritten = rewrite_glyph(slice, &map);
        new_glyf.extend_from_slice(&rewritten);
        while new_glyf.len() % 4 != 0 {
            new_glyf.push(0);
        }
    }
    loca_off.push(new_glyf.len() as u32);
    let mut new_loca = Vec::with_capacity(loca_off.len() * 4);
    for off in &loca_off {
        new_loca.extend_from_slice(&off.to_be_bytes());
    }

    let mut new_hmtx = Vec::with_capacity(old_ids.len() * 4);
    for old_id in &old_ids {
        let (adv, lsb) = hmtx_metric(hmtx, n_metrics, *old_id)?;
        new_hmtx.extend_from_slice(&adv.to_be_bytes());
        new_hmtx.extend_from_slice(&lsb.to_be_bytes());
    }

    let mut mapped = Vec::new();
    for cp in &wanted {
        if let Some(old) = cmap_glyph(cmap, *cp) {
            if let Some(new_id) = map.get(&old) {
                if *new_id != 0 {
                    mapped.push((*cp, *new_id));
                }
            }
        }
    }
    let new_cmap = build_cmap(&mapped)?;

    let mut new_head = head[..54].to_vec();
    new_head[8..12].copy_from_slice(&0u32.to_be_bytes());
    new_head[50..52].copy_from_slice(&1u16.to_be_bytes());

    let mut new_hhea = hhea[..36].to_vec();
    new_hhea[34..36].copy_from_slice(&(old_ids.len() as u16).to_be_bytes());

    let mut new_maxp = if maxp.len() >= 32 {
        maxp[..32].to_vec()
    } else {
        let mut m = vec![0u8; 32];
        m[..maxp.len()].copy_from_slice(maxp);
        m[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        m
    };
    new_maxp[4..6].copy_from_slice(&(old_ids.len() as u16).to_be_bytes());

    let mut blobs: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"cmap", new_cmap),
        (*b"glyf", new_glyf),
        (*b"head", new_head),
        (*b"hhea", new_hhea),
        (*b"hmtx", new_hmtx),
        (*b"loca", new_loca),
        (*b"maxp", new_maxp),
        (*b"name", minimal_name()),
        (*b"post", post_v3()),
    ];
    for tag in [b"OS/2", b"cvt ", b"fpgm", b"prep", b"gasp"] {
        if let Some(raw) = table(data, &tables, tag) {
            if raw.len() <= 32 * 1024 {
                blobs.push((*tag, raw.to_vec()));
            }
        }
    }
    blobs.sort_by(|a, b| a.0.cmp(&b.0));
    let font = pack_sfnt(&blobs)?;
    Some(fix_head_checksum(font))
}

fn collect_glyph(
    glyf: &[u8],
    loca: &[u8],
    loc_fmt: u16,
    num_glyphs: usize,
    id: u16,
    out: &mut Vec<u16>,
) -> Option<()> {
    if out.contains(&id) {
        return Some(());
    }
    if out.len() > 2048 {
        return None;
    }
    out.push(id);
    let slice = glyph_slice(glyf, loca, loc_fmt, num_glyphs, id)?;
    if slice.len() < 10 {
        return Some(());
    }
    let contours = i16::from_be_bytes([slice[0], slice[1]]);
    if contours >= 0 {
        return Some(());
    }
    let mut i = 10;
    loop {
        if i + 4 > slice.len() {
            return Some(());
        }
        let flags = u16::from_be_bytes([slice[i], slice[i + 1]]);
        let comp = u16::from_be_bytes([slice[i + 2], slice[i + 3]]);
        collect_glyph(glyf, loca, loc_fmt, num_glyphs, comp, out)?;
        i += 4;
        i += if flags & 0x0001 != 0 { 4 } else { 2 };
        if flags & 0x0008 != 0 {
            i += 2;
        } else if flags & 0x0040 != 0 {
            i += 4;
        } else if flags & 0x0080 != 0 {
            i += 8;
        }
        if flags & 0x0020 == 0 {
            break;
        }
    }
    Some(())
}

fn glyph_slice<'a>(
    glyf: &'a [u8],
    loca: &[u8],
    loc_fmt: u16,
    num_glyphs: usize,
    id: u16,
) -> Option<&'a [u8]> {
    let id = id as usize;
    if id >= num_glyphs {
        return None;
    }
    let start = loca_at(loca, loc_fmt, id)?;
    let end = loca_at(loca, loc_fmt, id + 1)?;
    if end < start || end > glyf.len() {
        return None;
    }
    Some(&glyf[start..end])
}

fn loca_at(loca: &[u8], fmt: u16, id: usize) -> Option<usize> {
    if fmt == 0 {
        Some(be16(loca, id * 2)? as usize * 2)
    } else {
        Some(be32(loca, id * 4)? as usize)
    }
}

fn rewrite_glyph(slice: &[u8], map: &BTreeMap<u16, u16>) -> Vec<u8> {
    if slice.len() < 10 {
        return slice.to_vec();
    }
    let contours = i16::from_be_bytes([slice[0], slice[1]]);
    if contours >= 0 {
        return slice.to_vec();
    }
    let mut out = slice.to_vec();
    let mut i = 10;
    loop {
        if i + 4 > out.len() {
            break;
        }
        let flags = u16::from_be_bytes([out[i], out[i + 1]]);
        let old = u16::from_be_bytes([out[i + 2], out[i + 3]]);
        let new_id = map.get(&old).copied().unwrap_or(0);
        out[i + 2..i + 4].copy_from_slice(&new_id.to_be_bytes());
        i += 4;
        let arg = if flags & 0x0001 != 0 { 4 } else { 2 };
        if i + arg > out.len() {
            break;
        }
        i += arg;
        let extra = if flags & 0x0008 != 0 {
            2
        } else if flags & 0x0040 != 0 {
            4
        } else if flags & 0x0080 != 0 {
            8
        } else {
            0
        };
        if i + extra > out.len() {
            break;
        }
        i += extra;
        if flags & 0x0020 == 0 {
            break;
        }
    }
    out
}

fn hmtx_metric(hmtx: &[u8], n_metrics: usize, id: u16) -> Option<(u16, i16)> {
    let id = id as usize;
    if n_metrics == 0 {
        return None;
    }
    if id < n_metrics {
        let at = id * 4;
        let adv = be16(hmtx, at)?;
        let lsb = be16(hmtx, at + 2)? as i16;
        return Some((adv, lsb));
    }
    let adv = be16(hmtx, (n_metrics - 1) * 4)?;
    let at = n_metrics * 4 + (id - n_metrics) * 2;
    let lsb = be16(hmtx, at).unwrap_or(0) as i16;
    Some((adv, lsb))
}

fn cmap_glyph(cmap: &[u8], cp: u32) -> Option<u16> {
    if cmap.len() < 4 {
        return None;
    }
    let n = be16(cmap, 2)? as usize;
    let mut best: Option<&[u8]> = None;
    let mut best_score = 0;
    for i in 0..n {
        let rec = 4 + i * 8;
        let platform = be16(cmap, rec)?;
        let encoding = be16(cmap, rec + 2)?;
        let off = be32(cmap, rec + 4)? as usize;
        let sub = cmap.get(off..)?;
        let score = match (platform, encoding) {
            (0, _) => 3,
            (3, 10) => 4,
            (3, 1) => 2,
            _ => 1,
        };
        if score >= best_score {
            best = Some(sub);
            best_score = score;
        }
    }
    let sub = best?;
    match be16(sub, 0)? {
        4 => cmap4(sub, cp),
        12 => cmap12(sub, cp),
        _ => None,
    }
}

fn cmap4(sub: &[u8], cp: u32) -> Option<u16> {
    if cp > 0xFFFF || sub.len() < 16 {
        return None;
    }
    let cp = cp as u16;
    let segs = be16(sub, 6)? as usize / 2;
    if segs == 0 {
        return None;
    }
    let ends = 14;
    let starts = ends + segs * 2 + 2;
    let deltas = starts + segs * 2;
    let offsets = deltas + segs * 2;
    if offsets + segs * 2 > sub.len() {
        return None;
    }
    for i in 0..segs {
        let end = be16(sub, ends + i * 2)?;
        let start = be16(sub, starts + i * 2)?;
        if cp < start || cp > end {
            continue;
        }
        let delta = be16(sub, deltas + i * 2)? as i16;
        let range = be16(sub, offsets + i * 2)?;
        if range == 0 {
            return Some((cp as i32 + delta as i32) as u16);
        }
        let glyph_at = offsets + i * 2 + range as usize + (cp - start) as usize * 2;
        let glyph = be16(sub, glyph_at)?;
        if glyph == 0 {
            return Some(0);
        }
        return Some((glyph as i32 + delta as i32) as u16);
    }
    None
}

fn cmap12(sub: &[u8], cp: u32) -> Option<u16> {
    if sub.len() < 16 {
        return None;
    }
    let groups = be32(sub, 12)? as usize;
    for i in 0..groups {
        let at = 16 + i * 12;
        let start = be32(sub, at)?;
        let end = be32(sub, at + 4)?;
        let glyph = be32(sub, at + 8)?;
        if cp >= start && cp <= end {
            let id = glyph + (cp - start);
            if id > u16::MAX as u32 {
                return None;
            }
            return Some(id as u16);
        }
    }
    None
}

fn build_cmap(mapped: &[(u32, u16)]) -> Option<Vec<u8>> {
    let mut pairs = mapped.to_vec();
    pairs.sort_by_key(|p| p.0);
    pairs.dedup_by_key(|p| p.0);
    let fmt12 = cmap_format12(&pairs);
    let bmp: Vec<(u16, u16)> = pairs
        .iter()
        .filter(|(cp, _)| *cp <= 0xFFFF)
        .map(|(cp, id)| (*cp as u16, *id))
        .collect();
    let fmt4 = cmap_format4(&bmp)?;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&2u16.to_be_bytes());
    let rec1 = 4 + 16;
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(rec1 as u32).to_be_bytes());
    let rec2 = rec1 + fmt4.len();
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&10u16.to_be_bytes());
    out.extend_from_slice(&(rec2 as u32).to_be_bytes());
    out.extend_from_slice(&fmt4);
    out.extend_from_slice(&fmt12);
    Some(out)
}

fn cmap_format4(pairs: &[(u16, u16)]) -> Option<Vec<u8>> {
    let segs = pairs.len() + 1;
    if segs > 4096 {
        return None;
    }
    let seg_x2 = (segs * 2) as u16;
    let mut search = 2u16;
    let mut entry = 0u16;
    while (search as usize) * 2 <= segs {
        search = search.saturating_mul(2);
        entry += 1;
    }
    search *= 2;
    let range_shift = seg_x2.wrapping_sub(search);
    let mut glyph_ids = Vec::new();
    let mut range_off = Vec::with_capacity(segs);
    let mut prior = 0usize;
    for (i, (cp, id)) in pairs.iter().enumerate() {
        // Bytes from this idRangeOffset word to the first glyph id of the segment.
        let rel = (segs - i) * 2 + prior * 2;
        range_off.push(rel as u16);
        glyph_ids.push(*id);
        let _ = cp;
        prior += 1;
    }
    range_off.push(0);
    let mut body = Vec::new();
    for (cp, _) in pairs {
        body.extend_from_slice(&cp.to_be_bytes());
    }
    body.extend_from_slice(&0xFFFFu16.to_be_bytes());
    body.extend_from_slice(&0u16.to_be_bytes());
    for (cp, _) in pairs {
        body.extend_from_slice(&cp.to_be_bytes());
    }
    body.extend_from_slice(&0xFFFFu16.to_be_bytes());
    for _ in 0..segs {
        body.extend_from_slice(&0u16.to_be_bytes());
    }
    for rel in range_off {
        body.extend_from_slice(&rel.to_be_bytes());
    }
    for id in glyph_ids {
        body.extend_from_slice(&id.to_be_bytes());
    }
    let length = 16 + body.len();
    if length > u16::MAX as usize {
        return None;
    }
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&(length as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&seg_x2.to_be_bytes());
    out.extend_from_slice(&search.to_be_bytes());
    out.extend_from_slice(&entry.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    out.extend_from_slice(&body);
    Some(out)
}

fn cmap_format12(pairs: &[(u32, u16)]) -> Vec<u8> {
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for (cp, id) in pairs {
        if let Some(last) = groups.last_mut() {
            if *cp == last.1 + 1 && *id as u32 == last.2 + (*cp - last.0) {
                last.1 = *cp;
                continue;
            }
        }
        groups.push((*cp, *cp, *id as u32));
    }
    let length = 16 + groups.len() * 12;
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(&12u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(length as u32).to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(groups.len() as u32).to_be_bytes());
    for (start, end, glyph) in groups {
        out.extend_from_slice(&start.to_be_bytes());
        out.extend_from_slice(&end.to_be_bytes());
        out.extend_from_slice(&glyph.to_be_bytes());
    }
    out
}

fn minimal_name() -> Vec<u8> {
    let text: [u16; 6] = [
        b'm' as u16,
        b'c' as u16,
        b'h' as u16,
        b'o' as u16,
        b's' as u16,
        b'e' as u16,
    ];
    let mut out = vec![0u8; 18];
    out[2..4].copy_from_slice(&1u16.to_be_bytes());
    out[4..6].copy_from_slice(&18u16.to_be_bytes());
    out[6..8].copy_from_slice(&3u16.to_be_bytes());
    out[8..10].copy_from_slice(&1u16.to_be_bytes());
    out[10..12].copy_from_slice(&0x0409u16.to_be_bytes());
    out[12..14].copy_from_slice(&1u16.to_be_bytes());
    out[14..16].copy_from_slice(&((text.len() * 2) as u16).to_be_bytes());
    for u in text {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out
}

fn post_v3() -> Vec<u8> {
    let mut out = vec![0u8; 32];
    out[0..4].copy_from_slice(&0x00030000u32.to_be_bytes());
    out
}

fn pack_sfnt(blobs: &[([u8; 4], Vec<u8>)]) -> Option<Vec<u8>> {
    let n = blobs.len();
    if n == 0 || n > 40 {
        return None;
    }
    let mut search = 1usize;
    let mut entry = 0u16;
    while search * 2 <= n {
        search *= 2;
        entry += 1;
    }
    let search_range = (search * 16) as u16;
    let range_shift = (n * 16 - search_range as usize) as u16;
    let mut cursor = 12 + n * 16;
    let mut placed = Vec::with_capacity(n);
    for (tag, bytes) in blobs {
        cursor = (cursor + 3) & !3;
        placed.push((*tag, cursor, bytes));
        cursor = cursor.checked_add(bytes.len())?;
    }
    let mut out = vec![0u8; cursor];
    out[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
    out[4..6].copy_from_slice(&(n as u16).to_be_bytes());
    out[6..8].copy_from_slice(&search_range.to_be_bytes());
    out[8..10].copy_from_slice(&entry.to_be_bytes());
    out[10..12].copy_from_slice(&range_shift.to_be_bytes());
    for (i, (tag, off, bytes)) in placed.iter().enumerate() {
        let rec = 12 + i * 16;
        out[rec..rec + 4].copy_from_slice(tag);
        let sum = checksum(bytes);
        out[rec + 4..rec + 8].copy_from_slice(&sum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&(*off as u32).to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
        out[*off..*off + bytes.len()].copy_from_slice(bytes);
    }
    Some(out)
}

fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut i = 0;
    while i < data.len() {
        let mut word = [0u8; 4];
        let n = (data.len() - i).min(4);
        word[..n].copy_from_slice(&data[i..i + n]);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
        i += 4;
    }
    sum
}

fn fix_head_checksum(mut font: Vec<u8>) -> Vec<u8> {
    let tables = match directory(&font, 0) {
        Some(t) => t,
        None => return font,
    };
    let Some(head) = tables.iter().find(|t| &t.tag == b"head") else {
        return font;
    };
    if head.off + 12 > font.len() {
        return font;
    }
    font[head.off + 8..head.off + 12].copy_from_slice(&0u32.to_be_bytes());
    let sum = checksum(&font);
    let adj = 0xB1B0AFBAu32.wrapping_sub(sum);
    font[head.off + 8..head.off + 12].copy_from_slice(&adj.to_be_bytes());
    let dir_sum = checksum(&font[head.off..head.off + head.len]);
    let rec = 12 + tables.iter().position(|t| &t.tag == b"head").unwrap_or(0) * 16;
    if rec + 8 <= font.len() {
        font[rec + 4..rec + 8].copy_from_slice(&dir_sum.to_be_bytes());
    }
    font
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_font() -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&2048u16.to_be_bytes());
        head[50..52].copy_from_slice(&1u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes());
        let glyph = simple_square();
        let mut glyf = glyph.clone();
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
        let mut loca = Vec::new();
        loca.extend_from_slice(&0u32.to_be_bytes());
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        let start = glyf.len();
        glyf.extend_from_slice(&glyph);
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
        loca[4..8].copy_from_slice(&(start as u32).to_be_bytes());
        loca[8..12].copy_from_slice(&(glyf.len() as u32).to_be_bytes());
        let mut hmtx = Vec::new();
        for _ in 0..2 {
            hmtx.extend_from_slice(&512u16.to_be_bytes());
            hmtx.extend_from_slice(&0i16.to_be_bytes());
        }
        let cmap = build_cmap(&[(0x4E2D, 1)]).unwrap();
        let blobs = vec![
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
        ];
        pack_sfnt(&blobs).unwrap()
    }

    fn simple_square() -> Vec<u8> {
        let mut g = Vec::new();
        g.extend_from_slice(&1i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&256i16.to_be_bytes());
        g.extend_from_slice(&256i16.to_be_bytes());
        g.extend_from_slice(&3u16.to_be_bytes());
        g.extend_from_slice(&0u16.to_be_bytes());
        g.extend_from_slice(&[1, 1, 1, 1]);
        for x in [0i16, 256, 256, 0] {
            g.extend_from_slice(&x.to_be_bytes());
        }
        for y in [0i16, 0, 256, 256] {
            g.extend_from_slice(&y.to_be_bytes());
        }
        g
    }

    #[test]
    fn subset_keeps_one_cjk_glyph() {
        let font = sample_font();
        let out = subset_face(&font, 0, "中A").expect("subset");
        assert!(out.len() < 8_000, "{}", out.len());
        let tables = directory(&out, 0).unwrap();
        let cmap = table(&out, &tables, b"cmap").unwrap();
        assert_eq!(cmap_glyph(cmap, 0x4E2D), Some(1));
        assert!(cmap_glyph(cmap, b'A' as u32).is_none());
        let glyf = table(&out, &tables, b"glyf").unwrap();
        let loca = table(&out, &tables, b"loca").unwrap();
        let slice = glyph_slice(glyf, loca, 1, 2, 1).unwrap();
        assert!(slice.len() > 10);
    }

    #[test]
    fn yahei_subset_is_small() {
        let path = r"C:\Windows\Fonts\msyh.ttc";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let out = subset_file(path, "中文默认板载").expect("yahei subset");
        assert!(out.len() < 400_000, "{}", out.len());
        assert!(out.starts_with(&[0, 1, 0, 0]));
        let tables = directory(&out, 0).unwrap();
        let cmap = table(&out, &tables, b"cmap").unwrap();
        let id = cmap_glyph(cmap, '中' as u32).expect("zhong");
        assert_ne!(id, 0);
    }
}
