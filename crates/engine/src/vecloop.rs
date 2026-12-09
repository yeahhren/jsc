use crate::builtins::arraybuffer::with_buffer;
use crate::builtins::typedarray::{view_of, Kind};
use crate::convert::{to_int32_f64, to_uint32_f64};
use crate::object::{Class, Obj};
use crate::value::{Value, View};

const BLOCK: usize = 512;
const MIN_TRIPS: i64 = 16;
const MAX_STACK: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    F64,
    F32,
    I32,
    U32,
    I16,
    U16,
    I8,
    U8,
    Arr,
    ArrI,
}

#[derive(Clone, Copy)]
pub struct Span {
    pub ty: Ty,
    pub ptr: *mut u8,
    pub len: usize,
    pub writable: bool,
}

impl Span {
    pub fn size(&self) -> usize {
        match self.ty {
            Ty::F64 | Ty::Arr => 8,
            Ty::F32 | Ty::I32 | Ty::U32 | Ty::ArrI => 4,
            Ty::I16 | Ty::U16 => 2,
            Ty::I8 | Ty::U8 => 1,
        }
    }

    pub fn bytes(&self) -> (usize, usize) {
        let s = self.ptr as usize;
        (s, s + self.len * self.size())
    }

    pub unsafe fn load_block(&self, start: usize, out: &mut [f64]) {
        let n = out.len();
        match self.ty {
            Ty::F64 | Ty::Arr => {
                let p = self.ptr as *const f64;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j));
                }
            }
            Ty::F32 => {
                let p = self.ptr as *const f32;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
            Ty::I32 => {
                let p = self.ptr as *const i32;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
            Ty::ArrI => {
                let p = self.ptr as *const i32;
                for j in 0..n {
                    let x = std::ptr::read_unaligned(p.add(start + j));
                    out[j] = if x == crate::elems::HOLE_INT { f64::NAN } else { x as f64 };
                }
            }
            Ty::U32 => {
                let p = self.ptr as *const u32;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
            Ty::I16 => {
                let p = self.ptr as *const i16;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
            Ty::U16 => {
                let p = self.ptr as *const u16;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
            Ty::I8 => {
                let p = self.ptr as *const i8;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
            Ty::U8 => {
                let p = self.ptr as *const u8;
                for j in 0..n {
                    out[j] = std::ptr::read_unaligned(p.add(start + j)) as f64;
                }
            }
        }
    }

    pub unsafe fn store_block(&self, start: usize, src: &[f64]) {
        let n = src.len();
        match self.ty {
            Ty::F64 => {
                let p = self.ptr as *mut f64;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), src[j]);
                }
            }
            Ty::Arr => {
                let p = self.ptr as *mut f64;
                for j in 0..n {
                    let x = src[j];
                    std::ptr::write_unaligned(p.add(start + j), if x != x { f64::NAN } else { x });
                }
            }
            Ty::F32 => {
                let p = self.ptr as *mut f32;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), src[j] as f32);
                }
            }
            Ty::I32 | Ty::ArrI => {
                let p = self.ptr as *mut i32;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), to_int32_f64(src[j]));
                }
            }
            Ty::U32 => {
                let p = self.ptr as *mut u32;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), to_uint32_f64(src[j]));
                }
            }
            Ty::I16 => {
                let p = self.ptr as *mut i16;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), to_int32_f64(src[j]) as i16);
                }
            }
            Ty::U16 => {
                let p = self.ptr as *mut u16;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), to_int32_f64(src[j]) as u16);
                }
            }
            Ty::I8 => {
                let p = self.ptr as *mut i8;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), to_int32_f64(src[j]) as i8);
                }
            }
            Ty::U8 => {
                let p = self.ptr as *mut u8;
                for j in 0..n {
                    std::ptr::write_unaligned(p.add(start + j), to_int32_f64(src[j]) as u8);
                }
            }
        }
    }
}

pub fn span_of(o: &Obj) -> Option<Span> {
    if let Some(v) = view_of(o) {
        let ty = match v.kind {
            Kind::Float64 => Ty::F64,
            Kind::Float32 => Ty::F32,
            Kind::Int32 => Ty::I32,
            Kind::Uint32 => Ty::U32,
            Kind::Int16 => Ty::I16,
            Kind::Uint16 => Ty::U16,
            Kind::Int8 => Ty::I8,
            Kind::Uint8 => Ty::U8,
            _ => return None,
        };
        let len = v.length()?;
        let (base, writable) = with_buffer(&v.buffer, |b| if b.detached { None } else { Some((b.bytes.as_mut_ptr(), !b.immutable)) }).flatten()?;
        return Some(Span { ty, ptr: unsafe { base.add(v.offset) }, len, writable });
    }
    let mut d = o.borrow_mut();
    if !matches!(d.class, Class::Array) || !d.props.array_plain() {
        return None;
    }
    let writable = d.props.extensible;
    if let Some(xs) = d.props.elems().i32s() {
        return Some(Span { ty: Ty::ArrI, ptr: xs.as_ptr() as *mut u8, len: xs.len(), writable: false });
    }
    let ex = d.props.elems_mut().f64s_mut()?;
    Some(Span { ty: Ty::Arr, ptr: ex.as_mut_ptr() as *mut u8, len: ex.len(), writable })
}

pub fn typed_get(o: &Obj, i: usize) -> Option<f64> {
    let v = view_of(o)?;
    let ty = match v.kind {
        Kind::Float64 => Ty::F64,
        Kind::Float32 => Ty::F32,
        Kind::Int32 => Ty::I32,
        Kind::Uint32 => Ty::U32,
        Kind::Int16 => Ty::I16,
        Kind::Uint16 => Ty::U16,
        Kind::Int8 => Ty::I8,
        Kind::Uint8 => Ty::U8,
        _ => return None,
    };
    let len = v.length()?;
    if i >= len {
        return None;
    }
    let base = with_buffer(&v.buffer, |b| if b.detached { None } else { Some(b.bytes.as_mut_ptr()) }).flatten()?;
    let sp = Span { ty, ptr: unsafe { base.add(v.offset) }, len, writable: true };
    let mut out = [0.0f64; 1];
    unsafe { sp.load_block(i, &mut out) };
    Some(out[0])
}

pub fn typed_set(o: &Obj, i: usize, x: f64) -> bool {
    let Some(v) = view_of(o) else { return false };
    let ty = match v.kind {
        Kind::Float64 => Ty::F64,
        Kind::Float32 => Ty::F32,
        Kind::Int32 => Ty::I32,
        Kind::Uint32 => Ty::U32,
        Kind::Int16 => Ty::I16,
        Kind::Uint16 => Ty::U16,
        Kind::Int8 => Ty::I8,
        Kind::Uint8 => Ty::U8,
        _ => return false,
    };
    let Some(len) = v.length() else { return false };
    if i >= len {
        return false;
    }
    let Some((base, writable)) = with_buffer(&v.buffer, |b| if b.detached { None } else { Some((b.bytes.as_mut_ptr(), !b.immutable)) }).flatten() else { return false };
    if !writable {
        return false;
    }
    let sp = Span { ty, ptr: unsafe { base.add(v.offset) }, len, writable };
    unsafe { sp.store_block(i, &[x]) };
    true
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tok {
    Load(u8, i16),
    Sc(u8),
    Const(f64),
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Not,
    Idx,
    Mask,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub store: bool,
    pub target: u8,
    pub toks: Vec<Tok>,
}

#[derive(Clone, Debug)]
pub struct Kernel {
    pub n_arr: usize,
    pub n_sc: usize,
    pub n_acc: usize,
    pub le: bool,
    pub mode: u8,
    pub stmts: Vec<Stmt>,
}

pub fn encode(k: &Kernel) -> Vec<u16> {
    let raw = encode_raw(k);
    let mut out = Vec::with_capacity(raw.len() * 4);
    for x in raw {
        for sh in [12u32, 8, 4, 0] {
            out.push(0x30 + ((x >> sh) & 0xF));
        }
    }
    out
}

pub fn decode(u: &[u16]) -> Option<Kernel> {
    if u.len() % 4 != 0 {
        return None;
    }
    let mut raw = Vec::with_capacity(u.len() / 4);
    for c in u.chunks(4) {
        let mut x = 0u16;
        for d in c {
            x = (x << 4) | d.checked_sub(0x30).filter(|v| *v < 16)?;
        }
        raw.push(x);
    }
    decode_raw(&raw)
}

fn encode_raw(k: &Kernel) -> Vec<u16> {
    let mut o: Vec<u16> = vec![k.n_arr as u16, k.n_sc as u16, k.n_acc as u16, k.le as u16 | (k.mode as u16) << 1, k.stmts.len() as u16];
    for s in &k.stmts {
        o.push(if s.store { 1 } else { 2 });
        o.push(s.target as u16);
        o.push(s.toks.len() as u16);
        for t in &s.toks {
            match t {
                Tok::Load(a, off) => {
                    o.push(1);
                    o.push(*a as u16);
                    o.push(*off as u16);
                }
                Tok::Sc(i) => {
                    o.push(2);
                    o.push(*i as u16);
                }
                Tok::Const(c) => {
                    let b = c.to_bits();
                    o.push(3);
                    o.push(b as u16);
                    o.push((b >> 16) as u16);
                    o.push((b >> 32) as u16);
                    o.push((b >> 48) as u16);
                }
                Tok::Add => o.push(4),
                Tok::Sub => o.push(5),
                Tok::Mul => o.push(6),
                Tok::Div => o.push(7),
                Tok::Mod => o.push(8),
                Tok::Neg => o.push(9),
                Tok::Lt => o.push(10),
                Tok::Le => o.push(11),
                Tok::Gt => o.push(12),
                Tok::Ge => o.push(13),
                Tok::Eq => o.push(14),
                Tok::Ne => o.push(15),
                Tok::Not => o.push(16),
                Tok::Idx => o.push(17),
                Tok::Mask => o.push(18),
            }
        }
    }
    o
}

fn decode_raw(u: &[u16]) -> Option<Kernel> {
    let mut p = 0usize;
    let mut next = || -> Option<u16> {
        let v = *u.get(p)?;
        p += 1;
        Some(v)
    };
    let n_arr = next()? as usize;
    let n_sc = next()? as usize;
    let n_acc = next()? as usize;
    let lw = next()?;
    let le = lw & 1 != 0;
    let mode = (lw >> 1) as u8;
    let n = next()? as usize;
    let mut stmts = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = next()?;
        let target = next()? as u8;
        let nt = next()? as usize;
        let mut toks = Vec::with_capacity(nt);
        for _ in 0..nt {
            let t = match next()? {
                1 => {
                    let a = next()? as u8;
                    let off = next()? as i16;
                    Tok::Load(a, off)
                }
                2 => Tok::Sc(next()? as u8),
                3 => {
                    let b0 = next()? as u64;
                    let b1 = next()? as u64;
                    let b2 = next()? as u64;
                    let b3 = next()? as u64;
                    Tok::Const(f64::from_bits(b0 | b1 << 16 | b2 << 32 | b3 << 48))
                }
                4 => Tok::Add,
                5 => Tok::Sub,
                6 => Tok::Mul,
                7 => Tok::Div,
                8 => Tok::Mod,
                9 => Tok::Neg,
                10 => Tok::Lt,
                11 => Tok::Le,
                12 => Tok::Gt,
                13 => Tok::Ge,
                14 => Tok::Eq,
                15 => Tok::Ne,
                16 => Tok::Not,
                17 => Tok::Idx,
                18 => Tok::Mask,
                _ => return None,
            };
            toks.push(t);
        }
        stmts.push(Stmt { store: kind == 1, target, toks });
    }
    Some(Kernel { n_arr, n_sc, n_acc, le, mode, stmts })
}

fn num_of(v: &Value) -> Option<f64> {
    match v.view() {
        View::Num(n) => Some(*n),
        _ => None,
    }
}

fn eval(k: &Kernel, toks: &[Tok], spans: &[Span], scalars: &[f64], lo: usize, base: usize, len: usize, pool: &mut Vec<Vec<f64>>) -> Option<usize> {
    let mut sp = 0usize;
    let mut ti = 0usize;
    while ti < toks.len() {
        let t = &toks[ti];
        ti += 1;
        if let (Tok::Const(c), Some(op)) = (t, toks.get(ti)) {
            if sp >= 1 && !matches!(op, Tok::Load(..) | Tok::Sc(_) | Tok::Const(_) | Tok::Neg | Tok::Not | Tok::Idx) {
                let c = *c;
                let a = &mut pool[sp - 1][..len];
                match op {
                    Tok::Add => a.iter_mut().for_each(|x| *x += c),
                    Tok::Sub => a.iter_mut().for_each(|x| *x -= c),
                    Tok::Mul => a.iter_mut().for_each(|x| *x *= c),
                    Tok::Div => a.iter_mut().for_each(|x| *x /= c),
                    Tok::Lt => a.iter_mut().for_each(|x| *x = (*x < c) as u8 as f64),
                    Tok::Le => a.iter_mut().for_each(|x| *x = (*x <= c) as u8 as f64),
                    Tok::Gt => a.iter_mut().for_each(|x| *x = (*x > c) as u8 as f64),
                    Tok::Ge => a.iter_mut().for_each(|x| *x = (*x >= c) as u8 as f64),
                    Tok::Eq => a.iter_mut().for_each(|x| *x = (*x == c) as u8 as f64),
                    Tok::Ne => a.iter_mut().for_each(|x| *x = (*x != c) as u8 as f64),
                    Tok::Mask => a.iter_mut().for_each(|x| *x = if *x != 0.0 { c } else { -0.0 }),
                    _ => a.iter_mut().for_each(|x| *x %= c),
                }
                ti += 1;
                continue;
            }
        }
        match t {
            Tok::Load(a, off) => {
                if sp >= MAX_STACK {
                    return None;
                }
                let start = (lo as i64 + base as i64 + *off as i64) as usize;
                unsafe { spans[*a as usize].load_block(start, &mut pool[sp][..len]) };
                sp += 1;
            }
            Tok::Sc(i) => {
                if sp >= MAX_STACK {
                    return None;
                }
                let x = scalars[*i as usize];
                pool[sp][..len].fill(x);
                sp += 1;
            }
            Tok::Const(c) => {
                if sp >= MAX_STACK {
                    return None;
                }
                pool[sp][..len].fill(*c);
                sp += 1;
            }
            Tok::Idx => {
                if sp >= MAX_STACK {
                    return None;
                }
                let s0 = (lo + base) as f64;
                for (j, x) in pool[sp][..len].iter_mut().enumerate() {
                    *x = s0 + j as f64;
                }
                sp += 1;
            }
            Tok::Not => {
                if sp == 0 {
                    return None;
                }
                for x in pool[sp - 1][..len].iter_mut() {
                    *x = if *x == 0.0 || *x != *x { 1.0 } else { 0.0 };
                }
            }
            Tok::Neg => {
                if sp == 0 {
                    return None;
                }
                for x in pool[sp - 1][..len].iter_mut() {
                    *x = -*x;
                }
            }
            bin => {
                if sp < 2 {
                    return None;
                }
                let (l, r) = pool.split_at_mut(sp - 1);
                let a = &mut l[sp - 2][..len];
                let b = &r[0][..len];
                match bin {
                    Tok::Add => a.iter_mut().zip(b).for_each(|(x, y)| *x += *y),
                    Tok::Sub => a.iter_mut().zip(b).for_each(|(x, y)| *x -= *y),
                    Tok::Mul => a.iter_mut().zip(b).for_each(|(x, y)| *x *= *y),
                    Tok::Div => a.iter_mut().zip(b).for_each(|(x, y)| *x /= *y),
                    Tok::Lt => a.iter_mut().zip(b).for_each(|(x, y)| *x = (*x < *y) as u8 as f64),
                    Tok::Le => a.iter_mut().zip(b).for_each(|(x, y)| *x = (*x <= *y) as u8 as f64),
                    Tok::Gt => a.iter_mut().zip(b).for_each(|(x, y)| *x = (*x > *y) as u8 as f64),
                    Tok::Ge => a.iter_mut().zip(b).for_each(|(x, y)| *x = (*x >= *y) as u8 as f64),
                    Tok::Eq => a.iter_mut().zip(b).for_each(|(x, y)| *x = (*x == *y) as u8 as f64),
                    Tok::Ne => a.iter_mut().zip(b).for_each(|(x, y)| *x = (*x != *y) as u8 as f64),
                    Tok::Mask => a.iter_mut().zip(b).for_each(|(x, y)| *x = if *x != 0.0 { *y } else { -0.0 }),
                    _ => a.iter_mut().zip(b).for_each(|(x, y)| *x %= *y),
                }
                sp -= 1;
            }
        }
    }
    let _ = k;
    if sp == 1 {
        Some(0)
    } else {
        None
    }
}

fn validate(k: &Kernel) -> bool {
    for s in &k.stmts {
        if s.store && s.target as usize >= k.n_arr {
            return false;
        }
        if !s.store && s.target as usize >= k.n_acc {
            return false;
        }
        let mut sp = 0usize;
        for t in &s.toks {
            match t {
                Tok::Load(a, _) => {
                    if *a as usize >= k.n_arr || sp >= MAX_STACK {
                        return false;
                    }
                    sp += 1;
                }
                Tok::Sc(i) => {
                    if *i as usize >= k.n_sc || sp >= MAX_STACK {
                        return false;
                    }
                    sp += 1;
                }
                Tok::Const(_) => {
                    if sp >= MAX_STACK {
                        return false;
                    }
                    sp += 1;
                }
                Tok::Idx => {
                    if sp >= MAX_STACK {
                        return false;
                    }
                    sp += 1;
                }
                Tok::Neg | Tok::Not => {
                    if sp == 0 {
                        return false;
                    }
                }
                _ => {
                    if sp < 2 {
                        return false;
                    }
                    sp -= 1;
                }
            }
        }
        if sp != 1 {
            return false;
        }
    }
    true
}

pub fn run(k: &Kernel, vals: &mut [Value]) -> Option<usize> {
    let need = 2 + k.n_arr + k.n_sc + k.n_acc;
    if vals.len() != need || !validate(k) {
        return None;
    }
    if k.mode != 0 {
        return run_hof(k, vals);
    }
    let lo_f = num_of(&vals[0])?;
    let hi_f = num_of(&vals[1])?;
    if !(lo_f.is_finite() && hi_f.is_finite()) || lo_f.fract() != 0.0 || lo_f.abs() > 1.0e12 || hi_f.abs() > 1.0e12 || lo_f < 0.0 {
        return None;
    }
    let lo = lo_f as i64;
    let end = if k.le { hi_f.floor() as i64 + 1 } else { hi_f.ceil() as i64 };
    let count = end - lo;
    if count < MIN_TRIPS {
        return None;
    }
    let count = count as usize;
    let mut spans: Vec<Span> = Vec::with_capacity(k.n_arr);
    for i in 0..k.n_arr {
        let View::Obj(o) = vals[2 + i].view() else { return None };
        spans.push(span_of(o)?);
    }
    let mut min_off = vec![0i64; k.n_arr];
    let mut max_off = vec![0i64; k.n_arr];
    let mut written = vec![false; k.n_arr];
    let mut off_nonzero = vec![false; k.n_arr];
    for s in &k.stmts {
        if s.store {
            let t = s.target as usize;
            if t >= k.n_arr {
                return None;
            }
            written[t] = true;
        }
        for t in &s.toks {
            if let Tok::Load(a, off) = t {
                let a = *a as usize;
                if a >= k.n_arr {
                    return None;
                }
                min_off[a] = min_off[a].min(*off as i64);
                max_off[a] = max_off[a].max(*off as i64);
                if *off != 0 {
                    off_nonzero[a] = true;
                }
            }
            if let Tok::Sc(i) = t {
                if *i as usize >= k.n_sc {
                    return None;
                }
            }
        }
    }
    let mut widened = false;
    for a in 0..k.n_arr {
        if written[a] && spans[a].ty == Ty::ArrI {
            if let View::Obj(o) = vals[2 + a].view() {
                o.borrow_mut().props.elems_mut().widen_dbl();
                widened = true;
            }
        }
    }
    if widened {
        for i in 0..k.n_arr {
            let View::Obj(o) = vals[2 + i].view() else { return None };
            spans[i] = span_of(o)?;
        }
    }
    for a in 0..k.n_arr {
        let first = lo + min_off[a];
        let last = lo + count as i64 - 1 + max_off[a];
        if first < 0 || last >= spans[a].len as i64 {
            return None;
        }
        if written[a] && !spans[a].writable {
            return None;
        }
    }
    for a in 0..k.n_arr {
        if !written[a] {
            continue;
        }
        for b in 0..k.n_arr {
            if a == b {
                continue;
            }
            let (as_, ae) = spans[a].bytes();
            let (bs, be) = spans[b].bytes();
            if as_ < be && bs < ae {
                let same = as_ == bs && spans[a].ty == spans[b].ty && spans[a].len == spans[b].len;
                if !same || off_nonzero[a] || off_nonzero[b] {
                    return None;
                }
            }
        }
        if off_nonzero[a] {
            return None;
        }
    }
    let mut scalars: Vec<f64> = Vec::with_capacity(k.n_sc);
    for i in 0..k.n_sc {
        scalars.push(num_of(&vals[2 + k.n_arr + i])?);
    }
    let mut accs: Vec<f64> = Vec::with_capacity(k.n_acc);
    for i in 0..k.n_acc {
        accs.push(num_of(&vals[2 + k.n_arr + k.n_sc + i])?);
    }
    let mut pool: Vec<Vec<f64>> = (0..MAX_STACK).map(|_| vec![0.0; BLOCK]).collect();
    let mut base = 0usize;
    while base < count {
        let len = (count - base).min(BLOCK);
        for s in &k.stmts {
            let Some(top) = eval(k, &s.toks, &spans, &scalars, lo as usize, base, len, &mut pool) else { return None };
            if s.store {
                let start = lo as usize + base;
                unsafe { spans[s.target as usize].store_block(start, &pool[top][..len]) };
            } else {
                let acc = &mut accs[s.target as usize];
                let mut a = *acc;
                for x in &pool[top][..len] {
                    a += *x;
                }
                *acc = a;
            }
        }
        base += len;
    }
    vals[0] = Value::Num((lo + count as i64) as f64);
    for (i, a) in accs.iter().enumerate() {
        vals[1 + i] = Value::Num(*a);
    }
    Some(1 + k.n_acc)
}

thread_local! {
    static POOL: std::cell::RefCell<Vec<Vec<f64>>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn run_hof(k: &Kernel, vals: &mut [Value]) -> Option<usize> {
    let mut pool = POOL.with(|p| std::mem::take(&mut *p.borrow_mut()));
    if pool.len() != MAX_STACK {
        pool = (0..MAX_STACK).map(|_| vec![0.0; BLOCK]).collect();
    }
    let r = run_hof_in(k, vals, &mut pool);
    POOL.with(|p| *p.borrow_mut() = pool);
    r
}

fn run_hof_in(k: &Kernel, vals: &mut [Value], pool: &mut Vec<Vec<f64>>) -> Option<usize> {
    if k.n_arr != 2 || k.n_sc != 0 || k.n_acc != 0 || k.stmts.len() != 1 || k.mode > 2 {
        return None;
    }
    let len_f = num_of(&vals[1])?;
    if !(len_f >= MIN_TRIPS as f64 && len_f <= 1.0e9) || len_f.fract() != 0.0 {
        return None;
    }
    let count = len_f as usize;
    let View::Obj(inp) = vals[2].view() else { return None };
    let View::Obj(acc) = vals[3].view() else { return None };
    let sp = span_of(inp)?;
    if !matches!(sp.ty, Ty::Arr | Ty::ArrI) || sp.len != count {
        return None;
    }
    unsafe {
        match sp.ty {
            Ty::Arr => {
                let xs = std::slice::from_raw_parts(sp.ptr as *const u64, count);
                let mut h = 0u64;
                for x in xs {
                    h |= (*x == crate::elems::HOLE_BITS) as u64;
                }
                if h != 0 {
                    return None;
                }
            }
            _ => {
                let xs = std::slice::from_raw_parts(sp.ptr as *const i32, count);
                let mut h = 0u32;
                for x in xs {
                    h |= (*x == crate::elems::HOLE_INT) as u32;
                }
                if h != 0 {
                    return None;
                }
            }
        }
    }
    {
        let a = acc.borrow();
        if !matches!(a.class, Class::Array) || !a.props.array_empty_plain() {
            return None;
        }
    }
    let spans = [sp];
    let toks = &k.stmts[0].toks;
    let mut base = 0usize;
    let out = if k.mode == 1 {
        let mut oi: Vec<i32> = Vec::with_capacity(count);
        let mut od: Vec<f64> = Vec::new();
        let mut dbl = false;
        while base < count {
            let len = (count - base).min(BLOCK);
            let top = eval(k, toks, &spans, &[], 0, base, len, pool)?;
            let r = &pool[top][..len];
            if !dbl {
                let mut ok = true;
                for x in r {
                    ok &= crate::elems::as_i32(*x).is_some();
                }
                if ok {
                    oi.extend(r.iter().map(|x| *x as i32));
                } else {
                    dbl = true;
                    od.reserve_exact(count);
                    od.extend(oi.iter().map(|x| *x as f64));
                    od.extend_from_slice(r);
                }
            } else {
                od.extend_from_slice(r);
            }
            base += len;
        }
        if dbl {
            crate::elems::Packed::D(od)
        } else {
            crate::elems::Packed::I(oi)
        }
    } else if sp.ty == Ty::ArrI {
        let src = unsafe { std::slice::from_raw_parts(sp.ptr as *const i32, count) };
        let mut oi: Vec<i32> = Vec::with_capacity(count + 1);
        let op = oi.as_mut_ptr();
        let mut n = 0usize;
        while base < count {
            let len = (count - base).min(BLOCK);
            let top = eval(k, toks, &spans, &[], 0, base, len, pool)?;
            let r = &pool[top][..len];
            let s = &src[base..base + len];
            for j in 0..len {
                let t = r[j];
                unsafe { *op.add(n) = s[j] };
                n += (t != 0.0 && t == t) as usize;
            }
            base += len;
        }
        unsafe { oi.set_len(n) };
        crate::elems::Packed::I(oi)
    } else {
        let src = unsafe { std::slice::from_raw_parts(sp.ptr as *const f64, count) };
        let mut od: Vec<f64> = Vec::with_capacity(count + 1);
        let op = od.as_mut_ptr();
        let mut n = 0usize;
        while base < count {
            let len = (count - base).min(BLOCK);
            let top = eval(k, toks, &spans, &[], 0, base, len, pool)?;
            let r = &pool[top][..len];
            let s = &src[base..base + len];
            for j in 0..len {
                let t = r[j];
                unsafe { *op.add(n) = s[j] };
                n += (t != 0.0 && t == t) as usize;
            }
            base += len;
        }
        unsafe { od.set_len(n) };
        crate::elems::Packed::D(od)
    };
    let mut a = acc.borrow_mut();
    if !a.props.array_install_packed(out) {
        return None;
    }
    Some(0)
}
