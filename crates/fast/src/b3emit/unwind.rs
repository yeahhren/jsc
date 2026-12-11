use super::backend::Frame;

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

pub fn win64(frame: &Frame) -> Option<Vec<u8>> {
    if frame.alloc_end > 255 || frame.saves.iter().any(|s| s.end > 255) {
        return None;
    }
    if frame.size % 16 != 0 {
        return None;
    }
    let depth = frame.saves.iter().map(|s| (-(s.fp_offset as i64)).max(0) as u32).max().unwrap_or(0);
    let fo = depth.div_ceil(16).min(15);
    if fo * 16 > frame.size {
        return None;
    }
    let mut codes: Vec<u16> = Vec::new();
    for s in frame.saves.iter().rev() {
        let off = s.fp_offset as i64 + 16 * fo as i64;
        if off < 0 {
            continue;
        }
        let at = s.end as u16;
        if s.gpr {
            if off % 8 != 0 {
                continue;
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
    }
    alloc(frame.alloc_end as u8, frame.size - 16 * fo, &mut codes);
    codes.push(frame.set_end as u16 | ((SET_FPREG as u16) << 8));
    alloc(frame.set_end as u8, 16 * fo, &mut codes);
    codes.push(frame.push_end as u16 | ((PUSH_NONVOL as u16 | ((RBP as u16) << 4)) << 8));
    let prolog = frame.saves.last().map(|s| s.end).unwrap_or(frame.alloc_end);
    let mut out = vec![1u8, prolog as u8, codes.len() as u8, RBP | ((fo as u8) << 4)];
    if codes.len() > 255 {
        return None;
    }
    for c in &codes {
        out.extend_from_slice(&c.to_le_bytes());
    }
    if codes.len() % 2 == 1 {
        out.extend_from_slice(&[0, 0]);
    }
    Some(out)
}
