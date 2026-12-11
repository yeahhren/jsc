use crate::value::View;
use crate::value::Value;
use std::mem::ManuallyDrop;

pub const VAL: u8 = 0;
pub const DBL: u8 = 1;
pub const BOOL: u8 = 2;
pub const INT: u8 = 3;
pub const HOLE_INT: i32 = i32::MIN;
pub const HOLE_BITS: u64 = 0x7FF0_0000_DEAD_BEEF;
pub const HOLE_BOOL: u8 = 2;
pub const INLINE_MAX: usize = 16;

pub enum Packed {
    I(Vec<i32>),
    D(Vec<f64>),
}

#[repr(C)]
pub struct Elems {
    ptr: *mut u8,
    cap: usize,
    len: usize,
    kind: u8,
    inl: bool,
    lo: std::cell::Cell<u32>,
}

impl Default for Elems {
    fn default() -> Elems {
        Elems { ptr: 8 as *mut u8, cap: 0, len: 0, kind: VAL, inl: false, lo: std::cell::Cell::new(0) }
    }
}

#[inline(always)]
fn kind_size(k: u8) -> usize {
    match k {
        VAL | DBL => 8,
        INT => 4,
        _ => 1,
    }
}

#[inline(always)]
fn kind_of(v: &Value) -> u8 {
    match v.view() {
        View::Num(n) => {
            if as_i32(n).is_some() {
                INT
            } else {
                DBL
            }
        }
        View::Bool(_) => BOOL,
        _ => VAL,
    }
}

impl Elems {
    #[inline]
    pub unsafe fn release(&mut self) {
        if self.inl {
            if self.kind == VAL {
                for i in 0..self.len {
                    let p = (self.ptr as *mut Value).add(i);
                    if crate::propvec::word_needs_drop((*p).to_bits()) {
                        std::ptr::drop_in_place(p);
                    }
                }
            }
        } else if self.cap > 0 {
            if self.kind == VAL {
                for i in 0..self.len {
                    let p = (self.ptr as *mut Value).add(i);
                    if crate::propvec::word_needs_drop((*p).to_bits()) {
                        std::ptr::drop_in_place(p);
                    }
                }
            }
            std::alloc::dealloc(self.ptr, std::alloc::Layout::from_size_align_unchecked(self.cap * kind_size(self.kind), kind_size(self.kind)));
        }
    }
}

impl Drop for Elems {
    fn drop(&mut self) {
        if self.inl {
            if self.kind == VAL {
                unsafe { std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.ptr as *mut Value, self.len)) };
            }
            return;
        }
        match self.kind {
            VAL => drop(self.take_vec::<Value>()),
            DBL => drop(self.take_vec::<f64>()),
            INT => drop(self.take_vec::<i32>()),
            _ => drop(self.take_vec::<u8>()),
        }
    }
}

#[inline(always)]
pub fn as_i32(x: f64) -> Option<i32> {
    let i = x as i32;
    if i as f64 == x && i != HOLE_INT && (i != 0 || x.to_bits() == 0) {
        Some(i)
    } else {
        None
    }
}

fn canon(x: f64) -> f64 {
    if x.to_bits() == HOLE_BITS {
        f64::NAN
    } else {
        x
    }
}

impl Elems {
    pub fn offsets(&self) -> (usize, usize, usize, usize, usize) {
        let base = self as *const Elems as usize;
        (
            std::ptr::addr_of!(self.ptr) as usize - base,
            std::ptr::addr_of!(self.len) as usize - base,
            std::ptr::addr_of!(self.cap) as usize - base,
            std::ptr::addr_of!(self.kind) as usize - base,
            std::ptr::addr_of!(self.lo) as usize - base,
        )
    }

    pub fn inl_offset(&self) -> usize {
        std::ptr::addr_of!(self.inl) as usize - self as *const Elems as usize
    }

    pub unsafe fn attach_inline(&mut self, buf: *mut u8, bytes: usize) {
        if self.len != 0 || self.cap != 0 || self.inl || bytes < 8 {
            return;
        }
        self.ptr = buf;
        self.kind = BOOL;
        self.cap = bytes;
        self.inl = true;
    }

    #[inline]
    pub fn is_inline(&self) -> bool {
        self.inl
    }

    fn take_vec<T>(&mut self) -> Vec<T> {
        if self.inl {
            let mut v: Vec<T> = Vec::with_capacity(self.cap.max(self.len).max(1));
            unsafe {
                std::ptr::copy_nonoverlapping(self.ptr as *const T, v.as_mut_ptr(), self.len);
                v.set_len(self.len);
            }
            self.inl = false;
            self.ptr = 8 as *mut u8;
            self.cap = 0;
            self.len = 0;
            return v;
        }
        let v = unsafe { Vec::from_raw_parts(self.ptr as *mut T, self.len, self.cap) };
        self.ptr = 8 as *mut u8;
        self.cap = 0;
        self.len = 0;
        v
    }

    fn put_vec<T>(&mut self, v: Vec<T>) {
        let mut v = ManuallyDrop::new(v);
        self.ptr = v.as_mut_ptr() as *mut u8;
        self.cap = v.capacity();
        self.len = v.len();
    }

    fn with<T, R>(&mut self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        let mut v = self.take_vec::<T>();
        let r = f(&mut v);
        self.put_vec(v);
        r
    }

    pub fn from_values(v: Vec<Value>) -> Elems {
        let mut e = Elems::default();
        e.install(v);
        e
    }

    pub fn install(&mut self, v: Vec<Value>) {
        *self = Elems::default();
        if !v.is_empty() && v.iter().all(|x| matches!(x.view(), View::Empty) || matches!(x.view(), View::Num(n) if as_i32(n).is_some())) && v.iter().any(|x| !x.is_empty()) {
            let out: Vec<i32> = v.iter().map(|x| if let View::Num(n) = x.view() { as_i32(n).unwrap_or(HOLE_INT) } else { HOLE_INT }).collect();
            self.put_vec(out);
            self.kind = INT;
        } else if !v.is_empty() && v.iter().all(|x| matches!(x.view(), View::Num(_) | View::Empty)) {
            let out: Vec<f64> = v.iter().map(|x| if let View::Num(n) = x.view() { canon(n) } else { f64::from_bits(HOLE_BITS) }).collect();
            self.put_vec(out);
            self.kind = DBL;
        } else if !v.is_empty() && v.iter().all(|x| matches!(x.view(), View::Bool(_) | View::Empty)) {
            let out: Vec<u8> = v.iter().map(|x| if let View::Bool(b) = x.view() { *b as u8 } else { HOLE_BOOL }).collect();
            self.put_vec(out);
            self.kind = BOOL;
        } else {
            self.put_vec(v);
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn kind(&self) -> u8 {
        self.kind
    }

    #[inline(always)]
    fn touch(&self, i: usize) {
        if (i as u64) < self.lo.get() as u64 {
            self.lo.set(i as u32);
        }
    }

    #[inline]
    pub fn lo(&self) -> usize {
        self.lo.get() as usize
    }

    #[inline]
    pub fn clear_lo(&self) {
        self.lo.set(u32::MAX);
    }

    pub fn widen_dbl(&mut self) {
        if self.kind == INT {
            let v = self.take_vec::<i32>();
            let mut out: Vec<f64> = Vec::with_capacity(v.capacity());
            out.extend(v.iter().map(|x| if *x == HOLE_INT { f64::from_bits(HOLE_BITS) } else { *x as f64 }));
            self.kind = DBL;
            self.put_vec(out);
        }
    }

    pub fn generalize(&mut self) {
        match self.kind {
            VAL => {}
            INT => {
                let v = self.take_vec::<i32>();
                let out: Vec<Value> = v.iter().map(|x| if *x == HOLE_INT { Value::Empty } else { Value::int(*x) }).collect();
                self.kind = VAL;
                self.put_vec(out);
            }
            DBL => {
                let v = self.take_vec::<f64>();
                let out: Vec<Value> = v.iter().map(|x| if x.to_bits() == HOLE_BITS { Value::Empty } else { Value::Num(*x) }).collect();
                self.kind = VAL;
                self.put_vec(out);
            }
            _ => {
                let v = self.take_vec::<u8>();
                let out: Vec<Value> = v.iter().map(|x| if *x == HOLE_BOOL { Value::Empty } else { Value::Bool(*x != 0) }).collect();
                self.kind = VAL;
                self.put_vec(out);
            }
        }
    }

    pub fn vals(&self) -> Option<&[Value]> {
        if self.kind == VAL {
            Some(unsafe { std::slice::from_raw_parts(self.ptr as *const Value, self.len) })
        } else {
            None
        }
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<Value> {
        if i >= self.len {
            return None;
        }
        unsafe {
            match self.kind {
                VAL => {
                    let v = &*(self.ptr as *const Value).add(i);
                    if v.is_empty() {
                        None
                    } else {
                        Some(v.clone())
                    }
                }
                DBL => {
                    let x = *(self.ptr as *const f64).add(i);
                    if x.to_bits() == HOLE_BITS {
                        None
                    } else {
                        Some(Value::Num(x))
                    }
                }
                INT => {
                    let x = *(self.ptr as *const i32).add(i);
                    if x == HOLE_INT {
                        None
                    } else {
                        Some(Value::int(x))
                    }
                }
                _ => match *self.ptr.add(i) {
                    HOLE_BOOL => None,
                    b => Some(Value::Bool(b != 0)),
                },
            }
        }
    }

    #[inline]
    pub fn present(&self, i: usize) -> bool {
        if i >= self.len {
            return false;
        }
        unsafe {
            match self.kind {
                VAL => !(*(self.ptr as *const Value).add(i)).is_empty(),
                DBL => (*(self.ptr as *const f64).add(i)).to_bits() != HOLE_BITS,
                INT => *(self.ptr as *const i32).add(i) != HOLE_INT,
                _ => *self.ptr.add(i) != HOLE_BOOL,
            }
        }
    }

    #[inline]
    fn fits(&self, v: &Value) -> bool {
        match self.kind {
            VAL => true,
            DBL => matches!(v.view(), View::Num(_) | View::Empty),
            INT => matches!(v.view(), View::Empty) || matches!(v.view(), View::Num(n) if as_i32(n).is_some()),
            _ => matches!(v.view(), View::Bool(_) | View::Empty),
        }
    }

    #[inline]
    fn adapt(&mut self, v: &Value) {
        if self.len == 0 && self.cap == 0 {
            self.kind = kind_of(v);
        } else if self.len == 0 && self.inl {
            let k = kind_of(v);
            if k != self.kind {
                self.cap = self.cap * kind_size(self.kind) / kind_size(k);
                self.kind = k;
            }
        } else if !self.fits(v) {
            self.conform(v);
        }
    }

    #[cold]
    fn conform(&mut self, v: &Value) {
        if self.kind == INT && matches!(v.view(), View::Num(_)) {
            self.widen_dbl();
        } else {
            self.generalize();
        }
    }

    #[inline]
    fn write(&mut self, i: usize, v: Value) -> Value {
        unsafe {
            match self.kind {
                VAL => {
                    self.touch(i);
                    std::mem::replace(&mut *(self.ptr as *mut Value).add(i), v)
                }
                DBL => {
                    let p = (self.ptr as *mut f64).add(i);
                    let old = *p;
                    *p = match v.view() {
                        View::Num(x) => canon(x),
                        _ => f64::from_bits(HOLE_BITS),
                    };
                    if old.to_bits() == HOLE_BITS {
                        Value::Empty
                    } else {
                        Value::Num(old)
                    }
                }
                INT => {
                    let p = (self.ptr as *mut i32).add(i);
                    let old = *p;
                    *p = match v.view() {
                        View::Num(x) => as_i32(x).unwrap_or(HOLE_INT),
                        _ => HOLE_INT,
                    };
                    if old == HOLE_INT {
                        Value::Empty
                    } else {
                        Value::int(old)
                    }
                }
                _ => {
                    let p = self.ptr.add(i);
                    let old = *p;
                    *p = match v.view() {
                        View::Bool(b) => *b as u8,
                        _ => HOLE_BOOL,
                    };
                    if old == HOLE_BOOL {
                        Value::Empty
                    } else {
                        Value::Bool(old != 0)
                    }
                }
            }
        }
    }

    #[inline]
    pub fn replace(&mut self, i: usize, v: Value) -> Value {
        self.adapt(&v);
        self.write(i, v)
    }

    #[inline]
    pub fn set(&mut self, i: usize, v: Value) {
        self.adapt(&v);
        drop(self.write(i, v));
    }

    pub fn f64s(&self) -> Option<&[f64]> {
        if self.kind == DBL {
            Some(unsafe { std::slice::from_raw_parts(self.ptr as *const f64, self.len) })
        } else {
            None
        }
    }

    pub fn i32s(&self) -> Option<&[i32]> {
        if self.kind == INT {
            Some(unsafe { std::slice::from_raw_parts(self.ptr as *const i32, self.len) })
        } else {
            None
        }
    }

    pub fn bools(&self) -> Option<&[u8]> {
        if self.kind == BOOL {
            Some(unsafe { std::slice::from_raw_parts(self.ptr, self.len) })
        } else {
            None
        }
    }

    pub fn splice(&mut self, start: usize, del: usize, items: Vec<Value>) {
        if self.len == 0 && self.cap == 0 {
            self.install(items);
            return;
        }
        for v in &items {
            if !self.fits(v) {
                self.conform(v);
            }
        }
        let end = start + del;
        match self.kind {
            VAL => {
                self.touch(start);
                self.with::<Value, _>(|x| {
                    x.splice(start..end, items);
                })
            }
            DBL => self.with::<f64, _>(|x| {
                x.splice(
                    start..end,
                    items.iter().map(|v| match v.view() {
                        View::Num(n) => canon(n),
                        _ => f64::from_bits(HOLE_BITS),
                    }),
                );
            }),
            INT => self.with::<i32, _>(|x| {
                x.splice(
                    start..end,
                    items.iter().map(|v| match v.view() {
                        View::Num(n) => as_i32(n).unwrap_or(HOLE_INT),
                        _ => HOLE_INT,
                    }),
                );
            }),
            _ => self.with::<u8, _>(|x| {
                x.splice(
                    start..end,
                    items.iter().map(|v| match v.view() {
                        View::Bool(b) => *b as u8,
                        _ => HOLE_BOOL,
                    }),
                );
            }),
        }
    }

    pub fn f64s_mut(&mut self) -> Option<&mut [f64]> {
        if self.kind == DBL {
            Some(unsafe { std::slice::from_raw_parts_mut(self.ptr as *mut f64, self.len) })
        } else {
            None
        }
    }

    pub fn reverse(&mut self) {
        self.lo.set(0);
        match self.kind {
            VAL => self.with::<Value, _>(|x| x.reverse()),
            DBL => self.with::<f64, _>(|x| x.reverse()),
            INT => self.with::<i32, _>(|x| x.reverse()),
            _ => self.with::<u8, _>(|x| x.reverse()),
        }
    }

    pub fn remove_first(&mut self) -> Option<Value> {
        if self.len == 0 {
            return None;
        }
        self.lo.set(0);
        Some(match self.kind {
            VAL => self.with::<Value, _>(|x| x.remove(0)),
            DBL => self.with::<f64, _>(|x| {
                let n = x.remove(0);
                if n.to_bits() == HOLE_BITS {
                    Value::Empty
                } else {
                    Value::Num(n)
                }
            }),
            INT => self.with::<i32, _>(|x| {
                let n = x.remove(0);
                if n == HOLE_INT {
                    Value::Empty
                } else {
                    Value::int(n)
                }
            }),
            _ => self.with::<u8, _>(|x| {
                let b = x.remove(0);
                if b == HOLE_BOOL {
                    Value::Empty
                } else {
                    Value::Bool(b != 0)
                }
            }),
        })
    }

    pub fn install_packed(&mut self, v: Packed) {
        *self = Elems::default();
        match v {
            Packed::I(x) if !x.is_empty() => {
                self.put_vec(x);
                self.kind = INT;
            }
            Packed::D(x) if !x.is_empty() => {
                let out: Vec<f64> = x.into_iter().map(|x| if x != x { f64::NAN } else { x }).collect();
                self.put_vec(out);
                self.kind = DBL;
            }
            _ => {}
        }
    }

    pub fn install_nums(&mut self, v: Vec<f64>) {
        *self = Elems::default();
        if v.is_empty() {
            return;
        }
        if v.iter().all(|x| as_i32(*x).is_some()) {
            let out: Vec<i32> = v.iter().map(|x| *x as i32).collect();
            self.put_vec(out);
            self.kind = INT;
        } else {
            let out: Vec<f64> = v.into_iter().map(|x| if x != x { f64::NAN } else { x }).collect();
            self.put_vec(out);
            self.kind = DBL;
        }
    }

    pub fn reserve_nums(&mut self, n: usize) {
        if self.len == 0 && self.cap == 0 {
            self.kind = INT;
        }
        self.reserve_total(n);
    }

    pub fn reserve_total(&mut self, n: usize) {
        match self.kind {
            VAL => self.with::<Value, _>(|x| x.reserve(n.saturating_sub(x.len()))),
            DBL => self.with::<f64, _>(|x| x.reserve(n.saturating_sub(x.len()))),
            INT => self.with::<i32, _>(|x| x.reserve(n.saturating_sub(x.len()))),
            _ => self.with::<u8, _>(|x| x.reserve(n.saturating_sub(x.len()))),
        }
    }

    #[inline]
    pub fn push(&mut self, v: Value) {
        self.adapt(&v);
        if self.len < self.cap {
            let i = self.len;
            unsafe {
                match self.kind {
                    VAL => {
                        self.touch(i);
                        std::ptr::write((self.ptr as *mut Value).add(i), v);
                    }
                    DBL => {
                        *(self.ptr as *mut f64).add(i) = match v.view() {
                            View::Num(n) => canon(n),
                            _ => f64::from_bits(HOLE_BITS),
                        }
                    }
                    INT => {
                        *(self.ptr as *mut i32).add(i) = match v.view() {
                            View::Num(n) => as_i32(n).unwrap_or(HOLE_INT),
                            _ => HOLE_INT,
                        }
                    }
                    _ => {
                        *self.ptr.add(i) = match v.view() {
                            View::Bool(b) => *b as u8,
                            _ => HOLE_BOOL,
                        }
                    }
                }
            }
            self.len = i + 1;
            return;
        }
        match self.kind {
            VAL => {
                self.touch(self.len);
                self.with::<Value, _>(|x| x.push(v))
            }
            DBL => self.with::<f64, _>(|x| {
                x.push(match v.view() {
                    View::Num(n) => canon(n),
                    _ => f64::from_bits(HOLE_BITS),
                })
            }),
            INT => self.with::<i32, _>(|x| {
                x.push(match v.view() {
                    View::Num(n) => as_i32(n).unwrap_or(HOLE_INT),
                    _ => HOLE_INT,
                })
            }),
            _ => self.with::<u8, _>(|x| {
                x.push(match v.view() {
                    View::Bool(b) => *b as u8,
                    _ => HOLE_BOOL,
                })
            }),
        }
    }

    pub fn truncate(&mut self, n: usize) {
        if n >= self.len {
            return;
        }
        match self.kind {
            VAL => self.with::<Value, _>(|x| x.truncate(n)),
            DBL => self.with::<f64, _>(|x| x.truncate(n)),
            INT => self.with::<i32, _>(|x| x.truncate(n)),
            _ => self.with::<u8, _>(|x| x.truncate(n)),
        }
    }

    pub fn pop(&mut self) -> Option<Value> {
        if self.len == 0 {
            return None;
        }
        match self.kind {
            VAL => self.with::<Value, _>(|x| x.pop()),
            DBL => self.with::<f64, _>(|x| x.pop().map(|n| if n.to_bits() == HOLE_BITS { Value::Empty } else { Value::Num(n) })),
            INT => self.with::<i32, _>(|x| x.pop().map(|n| if n == HOLE_INT { Value::Empty } else { Value::int(n) })),
            _ => self.with::<u8, _>(|x| x.pop().map(|b| if b == HOLE_BOOL { Value::Empty } else { Value::Bool(b != 0) })),
        }
    }

    #[inline]
    pub fn last_present(&self) -> bool {
        self.len > 0 && self.present(self.len - 1)
    }

    pub fn resize_holes(&mut self, n: usize) {
        if n <= self.len {
            return;
        }
        match self.kind {
            VAL => self.with::<Value, _>(|x| x.resize(n, Value::Empty)),
            DBL => self.with::<f64, _>(|x| x.resize(n, f64::from_bits(HOLE_BITS))),
            INT => self.with::<i32, _>(|x| x.resize(n, HOLE_INT)),
            _ => self.with::<u8, _>(|x| x.resize(n, HOLE_BOOL)),
        }
    }

    pub fn fill(&mut self, start: usize, end: usize, v: &Value) {
        if self.len == 0 {
            self.adapt(v);
        } else if !self.fits(v) {
            self.conform(v);
        }
        self.resize_holes(end);
        unsafe {
            match (self.kind, v.view()) {
                (INT, View::Num(x)) if as_i32(x).is_some() => {
                    let xi = as_i32(x).unwrap_or(HOLE_INT);
                    std::slice::from_raw_parts_mut((self.ptr as *mut i32).add(start), end - start).fill(xi);
                }
                (DBL, View::Num(x)) => {
                    let x = canon(x);
                    std::slice::from_raw_parts_mut((self.ptr as *mut f64).add(start), end - start).fill(x);
                }
                (BOOL, View::Bool(b)) => {
                    std::ptr::write_bytes(self.ptr.add(start), *b as u8, end - start);
                }
                _ => {
                    for i in start..end {
                        self.set(i, v.clone());
                    }
                }
            }
        }
    }

    pub fn take_values(&mut self) -> Vec<Value> {
        self.generalize();
        self.take_vec::<Value>()
    }

    pub fn present_count(&self) -> usize {
        (0..self.len).filter(|i| self.present(*i)).count()
    }

    pub fn present_indices(&self) -> Vec<u32> {
        (0..self.len).filter(|i| self.present(*i)).map(|i| i as u32).collect()
    }

    pub fn for_each_obj(&self, f: &mut dyn FnMut(&crate::object::Obj)) {
        self.for_each_obj_from(0, f);
    }

    pub fn for_each_obj_from(&self, from: usize, f: &mut dyn FnMut(&crate::object::Obj)) {
        if let Some(vs) = self.vals() {
            for v in vs.iter().skip(from) {
                if let View::Obj(o) = v.view() {
                    f(o);
                }
            }
        }
    }
}

impl Elems {
    pub fn append_range(&mut self, src: &Elems, s: usize, e: usize) {
        if e <= s {
            return;
        }
        if self.len == 0 && self.cap == 0 {
            self.kind = src.kind;
        }
        self.touch(self.len);
        let real_end = e.min(src.len).max(s);
        if self.kind == INT && src.kind == DBL {
            self.widen_dbl();
        }
        if self.kind != src.kind {
            self.generalize();
            for i in s..real_end {
                self.push(src.get(i).unwrap_or(Value::Empty));
            }
            if e > real_end {
                self.resize_holes(self.len + (e - real_end));
            }
            return;
        }
        let pad = e - real_end;
        unsafe {
            match self.kind {
                VAL => {
                    let part = std::slice::from_raw_parts((src.ptr as *const Value).add(s), real_end - s);
                    self.with::<Value, _>(|v| {
                        v.extend_from_slice(part);
                        v.resize(v.len() + pad, Value::Empty);
                    });
                }
                DBL => {
                    let part = std::slice::from_raw_parts((src.ptr as *const f64).add(s), real_end - s);
                    self.with::<f64, _>(|v| {
                        v.extend_from_slice(part);
                        v.resize(v.len() + pad, f64::from_bits(HOLE_BITS));
                    });
                }
                INT => {
                    let part = std::slice::from_raw_parts((src.ptr as *const i32).add(s), real_end - s);
                    self.with::<i32, _>(|v| {
                        v.extend_from_slice(part);
                        v.resize(v.len() + pad, HOLE_INT);
                    });
                }
                _ => {
                    let part = std::slice::from_raw_parts(src.ptr.add(s), real_end - s);
                    self.with::<u8, _>(|v| {
                        v.extend_from_slice(part);
                        v.resize(v.len() + pad, HOLE_BOOL);
                    });
                }
            }
        }
    }
}
