pub static ZERO: usize = 0;

#[inline(always)]
pub fn contains(addr: usize) -> bool {
    super::mm::in_heap(addr)
}

#[inline]
pub fn is_cell_start(p: usize) -> bool {
    super::mm::is_start(p)
}

pub fn find_cell(a: usize) -> Option<usize> {
    super::mm::find(a)
}

pub fn requested() -> bool {
    super::mm::requested()
}

pub fn handle_stats() -> usize {
    unsafe { super::handle::LIVE }
}
