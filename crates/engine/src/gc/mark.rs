use super::heap::*;
use super::sys;
use std::sync::atomic::{AtomicU64, Ordering};

#[inline(always)]
unsafe fn mark_word(h: *mut Heap, w: usize, acc: &mut usize) {
    let base = (*h).base;
    let off = w.wrapping_sub(base);
    let high = std::ptr::read_volatile(&(*h).high);
    if off >= high << BLOCK_SHIFT {
        return;
    }
    let mut bi = off >> BLOCK_SHIFT;
    let mut m = (*h).meta.add(bi);
    let mut kind = std::ptr::read_volatile(&(*m).kind);
    if kind == K_CONT {
        bi = (*m).head as usize;
        m = (*h).meta.add(bi);
        kind = std::ptr::read_volatile(&(*m).kind);
    }
    match kind {
        K_SMALL => {
            let size = (*m).size;
            let inb = off & (BLOCK - 1);
            let idx = ((inb as u64 * (*m).magic as u64) >> 32) as usize;
            if idx >= (*m).ncells as usize || idx >= 2048 {
                return;
            }
            let bit = 1u64 << (idx & 63);
            let word = AtomicU64::from_ptr((*m).marks.as_mut_ptr().add(idx >> 6));
            if word.load(Ordering::Relaxed) & bit != 0 {
                return;
            }
            if word.fetch_or(bit, Ordering::Relaxed) & bit != 0 {
                return;
            }
            *acc += size;
            let start = base + (bi << BLOCK_SHIFT) + idx * size;
            (*h).marks.push((start, size));
        }
        K_HEAD => {
            let word = AtomicU64::from_ptr((*m).marks.as_mut_ptr());
            if word.load(Ordering::Relaxed) & 1 != 0 {
                return;
            }
            if word.fetch_or(1, Ordering::Relaxed) & 1 != 0 {
                return;
            }
            let size = (*m).size;
            *acc += size;
            (*h).marks.push((base + (bi << BLOCK_SHIFT), size));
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
    match m.kind {
        K_SMALL => {
            let inb = off & (BLOCK - 1);
            let idx = ((inb as u64 * m.magic as u64) >> 32) as usize;
            if idx >= m.ncells as usize {
                return false;
            }
            (m.marks[idx >> 6] >> (idx & 63)) & 1 == 1
        }
        K_HEAD => m.marks[0] & 1 != 0,
        _ => false,
    }
}

pub unsafe fn drain(h: *mut Heap, acc: &mut usize) {
    let base = (*h).base;
    let reserved = (*h).reserved;
    while let Some((s, l)) = (*h).marks.pop() {
        let mut p = s;
        let e = s + (l & !3);
        while p + 8 <= e {
            let w = (p as *const usize).read_unaligned() & (crate::value::PTR_MASK as usize);
            if w.wrapping_sub(base) < reserved {
                mark_word(h, w, acc);
            }
            p += 4;
        }
    }
}

unsafe fn scan_range(h: *mut Heap, lo: usize, hi: usize, acc: &mut usize) {
    let base = (*h).base;
    let reserved = (*h).reserved;
    let mut p = (lo + 3) & !3;
    while p + 8 <= hi {
        let w = (p as *const usize).read_unaligned() & (crate::value::PTR_MASK as usize);
        if w.wrapping_sub(base) < reserved {
            mark_word(h, w, acc);
        }
        p += 4;
    }
}

pub unsafe fn scan_dirty(h: *mut Heap, push: bool, acc: &mut usize) -> bool {
    let base = (*h).base;
    let span = (*h).high << BLOCK_SHIFT;
    if span == 0 {
        return true;
    }
    let emit = |lo: usize, hi: usize, acc: &mut usize| {
        if push {
            (*h).marks.push((lo, hi - lo));
        } else {
            scan_range(h, lo, hi, acc);
        }
    };
    sys::dirty_pages(base, span, &mut |page| {
        let bi = (page - base) >> BLOCK_SHIFT;
        let m = (*h).meta.add(bi);
        let mut hm = m;
        let mut k = (*m).kind;
        if k == K_CONT {
            hm = (*h).meta.add((*m).head as usize);
            k = (*hm).kind;
        }
        match k {
            K_SMALL => {
                let size = (*hm).size;
                let n = ((*hm).ncells as usize).min(2048);
                let off = (page - base) & (BLOCK - 1);
                let first = off / size;
                let last = ((off + 4095) / size).min(n.saturating_sub(1));
                let bstart = page - off;
                let mut idx = first;
                while idx <= last {
                    if (*hm).marks[idx >> 6] >> (idx & 63) & 1 != 0 {
                        let cs = bstart + idx * size;
                        emit(cs.max(page), (cs + size).min(page + 4096), acc);
                    }
                    idx += 1;
                }
            }
            K_HEAD => {
                if (*hm).marks[0] & 1 != 0 {
                    emit(page, page + 4096, acc);
                }
            }
            _ => {}
        }
    })
}

pub unsafe fn roots(h: *mut Heap, acc: &mut usize) {
    lock_pins();
    for i in 0..(*h).pins.len() {
        let a = (*h).pins.get(i);
        mark_word(h, a, acc);
    }
    for i in 0..(*h).ranges.len() {
        let (p, n) = (*h).ranges.get(i);
        scan_range(h, p, p + n, acc);
    }
    unlock_pins();
    sys::static_ranges(&mut |lo, hi| scan_range(h, lo, hi, acc));
    if let Some((lo, hi)) = sys::tls_range() {
        scan_range(h, lo, hi, acc);
    }
    let (lo, hi) = sys::teb_slots();
    if lo != 0 {
        scan_range(h, lo, hi, acc);
    }
    let mut ctx = sys::Context::new();
    sys::capture(&mut ctx);
    let ctx = std::hint::black_box(&mut ctx);
    let sp = ctx as *mut sys::Context as usize;
    scan_range(h, sp, (*h).stack_hi, acc);
}
