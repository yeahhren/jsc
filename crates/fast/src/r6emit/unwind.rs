use super::backend::{Frame, Save};

const PUSH_NONVOL: u8 = 0;
const ALLOC_LARGE: u8 = 1;
const ALLOC_SMALL: u8 = 2;
const SET_FPREG: u8 = 3;
const SAVE_NONVOL: u8 = 4;
const SAVE_NONVOL_FAR: u8 = 5;
const SAVE_XMM128: u8 = 8;
const SAVE_XMM128_FAR: u8 = 9;
const RBP: u8 = 5;

fn alloc(at: u8, size: u32, out: &mut Vec<u16>) {
    if size == 0 {
        return;
    }
    if size <= 128 {
        out.push(at as u16 | ((ALLOC_SMALL as u16 | (((size / 8 - 1) as u16) << 4)) << 8));
    } else if size <= 512 * 1024 - 8 {
        out.push(at as u16 | ((ALLOC_LARGE as u16) << 8));
        out.push((size / 8) as u16);
    } else {
        out.push(at as u16 | ((ALLOC_LARGE as u16 | (1 << 4)) << 8));
        out.push(size as u16);
        out.push((size >> 16) as u16);
    }
}

fn save_codes(at: u16, s: &Save, off: i64) -> Vec<u16> {
    let mut codes = Vec::new();
    if s.gpr {
        if off % 8 != 0 {
            return codes;
        }
        if off / 8 <= 0xffff {
            codes.push(at | ((SAVE_NONVOL as u16 | ((s.reg as u16) << 4)) << 8));
            codes.push((off / 8) as u16);
        } else {
            codes.push(at | ((SAVE_NONVOL_FAR as u16 | ((s.reg as u16) << 4)) << 8));
            codes.push(off as u16);
            codes.push((off >> 16) as u16);
        }
    } else if s.wide && off % 16 == 0 {
        if off / 16 <= 0xffff {
            codes.push(at | ((SAVE_XMM128 as u16 | ((s.reg as u16) << 4)) << 8));
            codes.push((off / 16) as u16);
        } else {
            codes.push(at | ((SAVE_XMM128_FAR as u16 | ((s.reg as u16) << 4)) << 8));
            codes.push(off as u16);
            codes.push((off >> 16) as u16);
        }
    }
    codes
}

pub fn win64(frame: &Frame) -> Option<Vec<u8>> {
    let prolog = frame.saves.iter().map(|s| s.end).chain([frame.alloc_end, frame.set_end, frame.push_end]).max().unwrap_or(0);
    if prolog > 255 {
        return None;
    }
    if frame.size % 16 != 0 {
        return None;
    }
    if frame.saves.iter().any(|s| s.pushed && !s.gpr) {
        return None;
    }
    let pushed: u32 = frame.saves.iter().filter(|s| s.pushed).count() as u32 * 8;
    if pushed > frame.size {
        return None;
    }
    let depth = frame.saves.iter().filter(|s| !s.pushed).map(|s| (-(s.fp_offset as i64)).max(0) as u32).max().unwrap_or(0);
    let fo = if pushed != 0 { 0 } else { depth.div_ceil(16).min(15) };
    if fo * 16 + pushed > frame.size {
        return None;
    }
    let mut groups: Vec<(u32, Vec<u16>)> = Vec::new();
    for s in frame.saves.iter().rev() {
        let at = s.end as u16;
        if s.pushed {
            groups.push((s.end, vec![at | ((PUSH_NONVOL as u16 | ((s.reg as u16) << 4)) << 8)]));
            continue;
        }
        let off = s.fp_offset as i64 + 16 * fo as i64;
        if off < 0 {
            continue;
        }
        groups.push((s.end, save_codes(at, s, off)));
    }
    let mut a = Vec::new();
    alloc(frame.alloc_end as u8, frame.size - 16 * fo - pushed, &mut a);
    groups.push((frame.alloc_end, a));
    let mut f = vec![frame.set_end as u16 | ((SET_FPREG as u16) << 8)];
    alloc(frame.set_end as u8, 16 * fo, &mut f);
    groups.push((frame.set_end, f));
    groups.push((frame.push_end, vec![frame.push_end as u16 | ((PUSH_NONVOL as u16 | ((RBP as u16) << 4)) << 8)]));
    groups.sort_by(|x, y| y.0.cmp(&x.0));
    let codes: Vec<u16> = groups.into_iter().flat_map(|g| g.1).collect();
    if codes.len() > 255 {
        return None;
    }
    let mut out = vec![1u8, prolog as u8, codes.len() as u8, RBP | ((fo as u8) << 4)];
    for c in &codes {
        out.extend_from_slice(&c.to_le_bytes());
    }
    if codes.len() % 2 == 1 {
        out.extend_from_slice(&[0, 0]);
    }
    Some(out)
}
