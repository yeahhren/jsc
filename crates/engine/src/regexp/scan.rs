use super::program::UnitSet;

pub const MAX_RANGES: usize = 6;

pub fn ranges8(set: &UnitSet) -> Option<Vec<(u8, u8)>> {
    let mut out: Vec<(u8, u8)> = Vec::new();
    let mut c = 0u32;
    while c < 256 {
        if set.lo[(c >> 6) as usize] >> (c & 63) & 1 == 0 {
            c += 1;
            continue;
        }
        let a = c;
        while c < 256 && set.lo[(c >> 6) as usize] >> (c & 63) & 1 != 0 {
            c += 1;
        }
        out.push((a as u8, (c - 1) as u8));
        if out.len() > MAX_RANGES {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn ranges16(set: &UnitSet) -> Option<Vec<(u16, u16)>> {
    let mut out: Vec<(u16, u16)> = ranges8(set).unwrap_or_default().into_iter().map(|(a, b)| (a as u16, b as u16)).collect();
    if out.is_empty() && set.lo.iter().any(|w| *w != 0) {
        return None;
    }
    for &(a, b) in &set.hi {
        match out.last_mut() {
            Some(last) if a as u32 == last.1 as u32 + 1 => last.1 = b,
            _ => out.push((a, b)),
        }
        if out.len() > MAX_RANGES {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[inline(always)]
fn hit8(r: &[(u8, u8)], b: u8) -> bool {
    r.iter().any(|&(a, z)| b.wrapping_sub(a) <= z - a)
}

#[inline(always)]
fn hit16(r: &[(u16, u16)], u: u16) -> bool {
    r.iter().any(|&(a, z)| u.wrapping_sub(a) <= z - a)
}

#[cfg(target_arch = "x86_64")]
mod simd {
    use std::arch::x86_64::*;

    #[inline(always)]
    pub unsafe fn find8<const N: usize>(r: &[(u8, u8)], hay: &[u8]) -> usize {
        let mut lo = [_mm_setzero_si128(); N];
        let mut span = [_mm_setzero_si128(); N];
        for k in 0..N {
            lo[k] = _mm_set1_epi8(r[k].0 as i8);
            span[k] = _mm_set1_epi8((r[k].1 - r[k].0) as i8);
        }
        let zero = _mm_setzero_si128();
        let p = hay.as_ptr();
        let mut i = 0usize;
        while i + 16 <= hay.len() {
            let x = _mm_loadu_si128(p.add(i) as *const __m128i);
            let mut m = zero;
            for k in 0..N {
                let t = _mm_sub_epi8(x, lo[k]);
                m = _mm_or_si128(m, _mm_cmpeq_epi8(_mm_subs_epu8(t, span[k]), zero));
            }
            let bits = _mm_movemask_epi8(m);
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
        i
    }

    #[inline(always)]
    pub unsafe fn find16<const N: usize>(r: &[(u16, u16)], hay: &[u16]) -> usize {
        let mut lo = [_mm_setzero_si128(); N];
        let mut span = [_mm_setzero_si128(); N];
        for k in 0..N {
            lo[k] = _mm_set1_epi16(r[k].0 as i16);
            span[k] = _mm_set1_epi16((r[k].1 - r[k].0) as i16);
        }
        let zero = _mm_setzero_si128();
        let p = hay.as_ptr();
        let mut i = 0usize;
        while i + 8 <= hay.len() {
            let x = _mm_loadu_si128(p.add(i) as *const __m128i);
            let mut m = zero;
            for k in 0..N {
                let t = _mm_sub_epi16(x, lo[k]);
                m = _mm_or_si128(m, _mm_cmpeq_epi16(_mm_subs_epu16(t, span[k]), zero));
            }
            let bits = _mm_movemask_epi8(m);
            if bits != 0 {
                return i + (bits.trailing_zeros() / 2) as usize;
            }
            i += 8;
        }
        i
    }
}

pub fn find8(r: &[(u8, u8)], hay: &[u8]) -> Option<usize> {
    #[cfg(target_arch = "x86_64")]
    let start = unsafe {
        match r.len() {
            1 => simd::find8::<1>(r, hay),
            2 => simd::find8::<2>(r, hay),
            3 => simd::find8::<3>(r, hay),
            4 => simd::find8::<4>(r, hay),
            5 => simd::find8::<5>(r, hay),
            6 => simd::find8::<6>(r, hay),
            _ => 0,
        }
    };
    #[cfg(not(target_arch = "x86_64"))]
    let start = 0usize;
    hay[start..].iter().position(|&b| hit8(r, b)).map(|i| start + i)
}

pub fn find16(r: &[(u16, u16)], hay: &[u16]) -> Option<usize> {
    #[cfg(target_arch = "x86_64")]
    let start = unsafe {
        match r.len() {
            1 => simd::find16::<1>(r, hay),
            2 => simd::find16::<2>(r, hay),
            3 => simd::find16::<3>(r, hay),
            4 => simd::find16::<4>(r, hay),
            5 => simd::find16::<5>(r, hay),
            6 => simd::find16::<6>(r, hay),
            _ => 0,
        }
    };
    #[cfg(not(target_arch = "x86_64"))]
    let start = 0usize;
    hay[start..].iter().position(|&u| hit16(r, u)).map(|i| start + i)
}
