use std::cell::UnsafeCell;
use std::ops::{Deref, DerefMut};

#[cfg(debug_assertions)]
pub type DataCell<T> = std::cell::RefCell<T>;
#[cfg(debug_assertions)]
pub type DataRef<'a, T> = std::cell::Ref<'a, T>;
#[cfg(debug_assertions)]
pub type DataMut<'a, T> = std::cell::RefMut<'a, T>;

#[cfg(not(debug_assertions))]
pub type DataCell<T> = Fast<T>;
#[cfg(not(debug_assertions))]
pub type DataRef<'a, T> = FastRef<'a, T>;
#[cfg(not(debug_assertions))]
pub type DataMut<'a, T> = FastMut<'a, T>;

#[repr(transparent)]
pub struct Fast<T>(UnsafeCell<T>);

pub struct FastRef<'a, T>(&'a T);

pub struct FastMut<'a, T>(&'a mut T);

#[derive(Debug)]
pub struct Busy;

impl<T> Fast<T> {
    #[inline(always)]
    pub const fn new(v: T) -> Fast<T> {
        Fast(UnsafeCell::new(v))
    }

    #[inline(always)]
    pub fn as_ptr(&self) -> *mut T {
        self.0.get()
    }

    #[inline(always)]
    pub fn borrow(&self) -> FastRef<'_, T> {
        FastRef(unsafe { &*self.0.get() })
    }

    #[inline(always)]
    pub fn borrow_mut(&self) -> FastMut<'_, T> {
        FastMut(unsafe { &mut *self.0.get() })
    }

    #[inline(always)]
    pub fn try_borrow(&self) -> Result<FastRef<'_, T>, Busy> {
        Ok(self.borrow())
    }

    #[inline(always)]
    pub fn try_borrow_mut(&self) -> Result<FastMut<'_, T>, Busy> {
        Ok(self.borrow_mut())
    }

    #[inline(always)]
    pub fn get_mut(&mut self) -> &mut T {
        self.0.get_mut()
    }

    #[inline(always)]
    pub fn into_inner(self) -> T {
        self.0.into_inner()
    }
}

impl<T> Deref for FastRef<'_, T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        self.0
    }
}

impl<T> Deref for FastMut<'_, T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        self.0
    }
}

impl<T> DerefMut for FastMut<'_, T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        self.0
    }
}
