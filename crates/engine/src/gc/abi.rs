use super::handle;
use super::space::SPACE;

pub const ABI_VERSION: u32 = 1;

#[repr(C)]
pub struct AllocAbi {
    pub version: u32,
    pub header_size: u32,
    pub align: u32,
    pub start_granule_shift: u32,
    pub kind_obj: u32,
    pub kind_env: u32,
    pub flags_byte_offset: i32,
    pub flag_old: u32,
    pub cursor: *mut usize,
    pub limit: *const usize,
    pub heap_base: *const usize,
    pub starts_base: *const usize,
    pub serial: *mut u32,
    pub live: *mut usize,
    pub slow: unsafe extern "C" fn(u32, usize) -> *mut u8,
}

static mut ABI: Option<AllocAbi> = None;

#[no_mangle]
pub unsafe extern "C" fn ov_gc_alloc_slow(kind: u32, total: usize) -> *mut u8 {
    crate::objref::alloc_cell(kind as u8, total)
}

#[no_mangle]
pub unsafe extern "C" fn ov_gc_alloc_abi() -> *const AllocAbi {
    let a = &mut *std::ptr::addr_of_mut!(ABI);
    if a.is_none() {
        let s = SPACE.get();
        *a = Some(AllocAbi {
            version: ABI_VERSION,
            header_size: handle::HEADER as u32,
            align: 16,
            start_granule_shift: 4,
            kind_obj: handle::K_OBJ as u32,
            kind_env: handle::K_ENV as u32,
            flags_byte_offset: -12,
            flag_old: handle::F_OLD as u32,
            cursor: std::ptr::addr_of_mut!((*s).cur),
            limit: std::ptr::addr_of!((*s).lim),
            heap_base: std::ptr::addr_of!((*s).base),
            starts_base: std::ptr::addr_of!((*s).starts),
            serial: std::ptr::addr_of_mut!(handle::SERIAL),
            live: std::ptr::addr_of_mut!(handle::LIVE),
            slow: ov_gc_alloc_slow,
        });
    }
    a.as_ref().unwrap() as *const AllocAbi
}
