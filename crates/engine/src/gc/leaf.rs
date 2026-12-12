use super::handle::HEADER;

#[repr(C)]
struct LeafCell<T> {
    data: T,
}

const _: () = assert!(std::mem::offset_of!(LeafCell<u64>, data) == crate::value::BIG_OFF as usize);

#[inline]
pub fn alloc<T>(kind: u8, data: T) -> usize {
    let cell = LeafCell { data };
    if super::on_engine() {
        unsafe {
            let p = crate::objref::alloc_cell(kind, std::mem::size_of::<LeafCell<T>>() + HEADER) as *mut LeafCell<T>;
            p.write(cell);
            if std::mem::needs_drop::<T>() {
                super::mm::own(p as usize);
            }
            p as usize
        }
    } else {
        Box::leak(Box::new(cell)) as *mut LeafCell<T> as usize
    }
}

#[inline]
pub unsafe fn finalize<T>(p: usize) {
    std::ptr::drop_in_place((p + crate::value::BIG_OFF as usize) as *mut T);
}
