use super::trace::{Trace, Tracer};
use crate::value::Value;
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};

static mut HELD: Vec<*const dyn Trace> = Vec::new();
static mut SLICES: Vec<(*const Value, usize)> = Vec::new();
static mut SHARED: Vec<Box<dyn Fn(&mut dyn Tracer) -> bool>> = Vec::new();
static mut PERM: Vec<usize> = Vec::new();
static mut PENDING: Vec<usize> = Vec::new();
static mut TRACERS: Vec<fn(&mut dyn Tracer)> = Vec::new();

pub fn perm(w: u64) {
    if (w >> crate::value::TAG_SHIFT).wrapping_sub(crate::value::T_STR) >= 4 {
        return;
    }
    let p = (w & crate::value::PTR_MASK) as usize;
    if !super::space::contains(p) {
        return;
    }
    unsafe {
        let h = super::handle::header(p);
        if (*h).has(super::handle::F_PERM) {
            return;
        }
        (*h).set_flag(super::handle::F_PERM);
        (*std::ptr::addr_of_mut!(PERM)).push(p);
        if !(*h).has(super::handle::F_OLD) {
            (*std::ptr::addr_of_mut!(PENDING)).push(p);
        }
        super::collect::shade_obj(p);
    }
}

pub fn add_tracer(f: fn(&mut dyn Tracer)) {
    unsafe { (*std::ptr::addr_of_mut!(TRACERS)).push(f) }
}

pub fn trace_perm(t: &mut dyn Tracer, minor: bool) {
    unsafe {
        if minor {
            for p in (*std::ptr::addr_of_mut!(PENDING)).drain(..) {
                t.leaf(p);
            }
        } else {
            for &p in (*std::ptr::addr_of!(PERM)).iter() {
                t.leaf(p);
            }
        }
        for f in (*std::ptr::addr_of!(TRACERS)).iter() {
            f(t);
        }
    }
}

pub fn share<T: Trace + 'static>(w: std::rc::Weak<T>) {
    unsafe {
        (*std::ptr::addr_of_mut!(SHARED)).push(Box::new(move |t| match w.upgrade() {
            Some(r) => {
                r.trace(t);
                true
            }
            None => false,
        }))
    };
}

pub fn trace_shared(t: &mut dyn Tracer) {
    unsafe {
        for f in (*std::ptr::addr_of!(SHARED)).iter() {
            f(t);
        }
    }
}

pub fn trace_minor(t: &mut dyn Tracer) {
    unsafe {
        (*std::ptr::addr_of_mut!(SHARED)).retain(|f| f(t));
    }
}

pub struct Rooted<T: Trace + 'static> {
    b: ManuallyDrop<Box<T>>,
}

impl<T: Trace + 'static> Rooted<T> {
    pub fn new(v: T) -> Rooted<T> {
        let b = Box::new(v);
        unsafe { (*std::ptr::addr_of_mut!(HELD)).push(&*b as &dyn Trace as *const dyn Trace) };
        Rooted { b: ManuallyDrop::new(b) }
    }

    fn unregister(&self) {
        let p = &**self.b as *const T as *const ();
        unsafe {
            let held = &mut *std::ptr::addr_of_mut!(HELD);
            if let Some(i) = held.iter().rposition(|q| *q as *const () == p) {
                held.swap_remove(i);
            }
        }
    }

    pub fn into_inner(mut self) -> T {
        self.unregister();
        let b = unsafe { ManuallyDrop::take(&mut self.b) };
        std::mem::forget(self);
        *b
    }
}

impl<T: Trace + 'static> Drop for Rooted<T> {
    fn drop(&mut self) {
        self.unregister();
        unsafe { ManuallyDrop::drop(&mut self.b) };
    }
}

impl<T: Trace + 'static> Deref for Rooted<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.b
    }
}

impl<T: Trace + 'static> DerefMut for Rooted<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.b
    }
}

pub struct RootedIter<T: Trace + Clone + 'static> {
    r: Rooted<Vec<T>>,
    i: usize,
}

impl<T: Trace + Clone + 'static> Iterator for RootedIter<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        let x = self.r.get(self.i).cloned();
        self.i += 1;
        x
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.r.len().saturating_sub(self.i);
        (n, Some(n))
    }
}

impl<T: Trace + Clone + 'static> IntoIterator for Rooted<Vec<T>> {
    type Item = T;
    type IntoIter = RootedIter<T>;

    fn into_iter(self) -> RootedIter<T> {
        RootedIter { r: self, i: 0 }
    }
}

impl<'a, T: Trace + 'static> IntoIterator for &'a Rooted<Vec<T>> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> std::slice::Iter<'a, T> {
        self.iter()
    }
}

impl<T: Trace + 'static> Default for Rooted<Vec<T>> {
    fn default() -> Self {
        Rooted::new(Vec::new())
    }
}

pub struct Held(*const ());

impl Held {
    pub unsafe fn new(p: *const dyn Trace) -> Held {
        (*std::ptr::addr_of_mut!(HELD)).push(p);
        Held(p as *const ())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        unsafe {
            let held = &mut *std::ptr::addr_of_mut!(HELD);
            if let Some(i) = held.iter().rposition(|q| *q as *const () == self.0) {
                held.swap_remove(i);
            }
        }
    }
}

pub struct ArgsRoot;

impl ArgsRoot {
    #[inline(always)]
    pub fn new(this: &Value, args: &[Value]) -> ArgsRoot {
        unsafe {
            let s = &mut *std::ptr::addr_of_mut!(SLICES);
            s.push((this as *const Value, 1));
            s.push((args.as_ptr(), args.len()));
        }
        ArgsRoot
    }

    #[inline(always)]
    pub fn args(args: &[Value]) -> ArgsRoot {
        unsafe {
            let s = &mut *std::ptr::addr_of_mut!(SLICES);
            s.push((args.as_ptr(), 0));
            s.push((args.as_ptr(), args.len()));
        }
        ArgsRoot
    }
}

impl Drop for ArgsRoot {
    #[inline(always)]
    fn drop(&mut self) {
        unsafe {
            let s = &mut *std::ptr::addr_of_mut!(SLICES);
            let n = s.len();
            s.truncate(n - 2);
        }
    }
}

pub fn trace(t: &mut dyn Tracer) {
    unsafe {
        for p in (*std::ptr::addr_of!(HELD)).iter() {
            (**p).trace(t);
        }
        for &(p, n) in (*std::ptr::addr_of!(SLICES)).iter() {
            std::slice::from_raw_parts(p, n).trace(t);
        }
    }
}
