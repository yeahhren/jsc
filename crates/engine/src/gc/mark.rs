use super::heap::*;
use super::sys;

#[inline(always)]
unsafe fn mark_word(h: &mut Heap, w: usize) {
    let off = w.wrapping_sub(h.base);
    if off >= h.high << BLOCK_SHIFT {
        return;
    }
    let mut bi = off >> BLOCK_SHIFT;
    let mut m = h.meta(bi);
    if m.kind == K_CONT {
        bi = m.head as usize;
        m = h.meta(bi);
    }
    match m.kind {
        K_SMALL => {
            let inb = off & (BLOCK - 1);
            let idx = ((inb as u64 * m.magic as u64) >> 32) as usize;
            if idx >= m.ncells as usize {
                return;
            }
            let bit = 1u64 << (idx & 63);
            let word = m.marks.get_unchecked_mut(idx >> 6);
            if *word & bit != 0 {
                return;
            }
            *word |= bit;
            let start = h.base + (bi << BLOCK_SHIFT) + idx * m.size;
            let size = m.size;
            h.marks.push((start, size));
        }
        K_HEAD => {
            if m.marks[0] & 1 != 0 {
                return;
            }
            m.marks[0] = 1;
            let start = h.base + (bi << BLOCK_SHIFT);
            let size = m.size;
            h.marks.push((start, size));
        }
        _ => {}
    }
}

pub unsafe fn is_marked(h: &Heap, w: usize) -> bool {
    let off = w.wrapping_sub(h.base);
    if off >= h.high << BLOCK_SHIFT {
        return true;
    }
    let mut bi = off >> BLOCK_SHIFT;
    let mut m = h.meta(bi);
    if m.kind == K_CONT {
        bi = m.head as usize;
        m = h.meta(bi);
    }
    let _ = bi;
    match m.kind {
        K_SMALL => {
            let inb = off & (BLOCK - 1);
            let idx = ((inb as u64 * m.magic as u64) >> 32) as usize;
            if idx >= m.ncells as usize {
                return false;
            }
            m.marks[idx >> 6] >> (idx & 63) & 1 == 1
        }
        K_HEAD => m.marks[0] & 1 != 0,
        _ => false,
    }
}

unsafe fn drain(h: &mut Heap) {
    while let Some((s, l)) = h.marks.pop() {
        let mut p = s;
        let e = s + (l & !3);
        while p + 8 <= e {
            let w = (p as *const usize).read_unaligned();
            if w.wrapping_sub(h.base) < h.reserved {
                mark_word(h, w);
            }
            p += 4;
        }
    }
}

unsafe fn scan_range(h: &mut Heap, lo: usize, hi: usize) {
    let mut p = (lo + 3) & !3;
    while p + 8 <= hi {
        let w = (p as *const usize).read_unaligned();
        if w.wrapping_sub(h.base) < h.reserved {
            mark_word(h, w);
        }
        p += 4;
    }
    drain(h);
}

#[inline(never)]
pub unsafe fn run(h: &mut Heap) {
    h.marks.clear();
    lock_pins();
    for i in 0..h.pins.len() {
        let a = h.pins.get(i);
        mark_word(h, a);
    }
    drain(h);
    for i in 0..h.ranges.len() {
        let (p, n) = h.ranges.get(i);
        scan_range(h, p, p + n);
    }
    unlock_pins();
    let hp = h as *mut Heap;
    sys::static_ranges(&mut |lo, hi| scan_range(&mut *hp, lo, hi));
    if let Some((lo, hi)) = sys::tls_range() {
        scan_range(h, lo, hi);
    }
    let (lo, hi) = sys::teb_slots();
    if lo != 0 {
        scan_range(h, lo, hi);
    }
    let mut ctx = sys::Context::new();
    sys::capture(&mut ctx);
    let ctx = std::hint::black_box(&mut ctx);
    let sp = ctx as *mut sys::Context as usize;
    scan_range(h, sp, h.stack_hi);
    super::weak::process(h);
}
