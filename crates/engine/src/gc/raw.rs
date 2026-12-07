use super::sys;

pub struct RawVec<T: Copy> {
    ptr: *mut T,
    len: usize,
    cap: usize,
    committed: usize,
}

impl<T: Copy> RawVec<T> {
    pub const fn empty() -> RawVec<T> {
        RawVec { ptr: std::ptr::null_mut(), len: 0, cap: 0, committed: 0 }
    }

    pub unsafe fn init(&mut self, max_items: usize) -> bool {
        let bytes = max_items * std::mem::size_of::<T>();
        let p = sys::reserve(bytes) as *mut T;
        if p.is_null() {
            return false;
        }
        self.ptr = p;
        self.cap = max_items;
        self.len = 0;
        self.committed = 0;
        true
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub unsafe fn push(&mut self, v: T) -> bool {
        let need = (self.len + 1) * std::mem::size_of::<T>();
        if need > self.committed && !self.grow(need) {
            return false;
        }
        self.ptr.add(self.len).write(v);
        self.len += 1;
        true
    }

    #[inline]
    pub unsafe fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.ptr.add(self.len).read())
    }

    #[inline]
    pub unsafe fn get(&self, i: usize) -> T {
        self.ptr.add(i).read()
    }

    #[inline]
    pub unsafe fn set(&mut self, i: usize, v: T) {
        self.ptr.add(i).write(v);
    }

    #[inline]
    pub unsafe fn slot(&mut self, i: usize) -> *mut T {
        self.ptr.add(i)
    }

    #[cold]
    unsafe fn grow(&mut self, need: usize) -> bool {
        let max = self.cap * std::mem::size_of::<T>();
        if need > max {
            return false;
        }
        let step = (self.committed * 2).max(1 << 20).max(need);
        let target = step.min(max);
        let start = self.ptr as usize + self.committed;
        if !sys::commit(start as *mut u8, target - self.committed) {
            return false;
        }
        self.committed = target;
        true
    }
}
