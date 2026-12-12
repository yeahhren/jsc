pub const TAG_SHIFT: u32 = 48;
pub const T_OBJ: u64 = 0xFFFE;
pub const T_ENV: u64 = 0xFFFF;
pub const PTR_MASK: u64 = (1 << TAG_SHIFT) - 1;

pub const K_OBJ: u8 = 1;
pub const K_ENV: u8 = 2;
pub const K_SYM: u8 = 3;
pub const K_BIG: u8 = 4;
pub const K_STR: u8 = 5;
pub const K_BUF: u8 = 6;

pub const F_MARK: u8 = 1;
pub const F_OLD: u8 = 2;
pub const F_REMEMBERED: u8 = 4;
pub const F_GRAY: u8 = 8;
pub const F_PINNED: u8 = 16;
pub const F_DEAD: u8 = 32;
pub const F_PERM: u8 = 64;

pub const HEADER: usize = 16;

pub static mut SERIAL: u32 = 0;
pub static mut LIVE: usize = 0;

#[inline(always)]
pub unsafe fn next_serial() -> u32 {
    SERIAL = SERIAL.wrapping_add(1);
    LIVE += 1;
    SERIAL
}

#[repr(C)]
pub struct Header {
    pub w0: u64,
    pub size: u64,
}

impl Header {
    #[inline(always)]
    pub fn serial(&self) -> u32 {
        self.w0 as u32
    }

    #[inline(always)]
    pub fn flags(&self) -> u8 {
        (self.w0 >> 32) as u8
    }

    #[inline(always)]
    pub fn kind(&self) -> u8 {
        (self.w0 >> 40) as u8
    }

    #[inline(always)]
    pub fn set_flag(&mut self, f: u8) {
        self.w0 |= (f as u64) << 32;
    }

    #[inline(always)]
    pub fn clear_flag(&mut self, f: u8) {
        self.w0 &= !((f as u64) << 32);
    }

    #[inline(always)]
    pub fn has(&self, f: u8) -> bool {
        (self.w0 >> 32) as u8 & f != 0
    }

    #[inline(always)]
    pub fn new(serial: u32, kind: u8, flags: u8, size: usize) -> Header {
        Header { w0: serial as u64 | (flags as u64) << 32 | (kind as u64) << 40, size: size as u64 }
    }
}

#[inline(always)]
pub unsafe fn header_of(payload: *mut u8) -> *mut Header {
    payload.sub(HEADER) as *mut Header
}

#[inline(always)]
pub fn serial_of(p: usize) -> u32 {
    unsafe { (*header(p)).serial() }
}

#[inline(always)]
pub unsafe fn header(p: usize) -> *mut Header {
    (p - HEADER) as *mut Header
}

#[inline(always)]
pub fn word_of(tag: u64, p: usize) -> u64 {
    (tag << TAG_SHIFT) | p as u64
}

#[inline(always)]
pub fn cell_word(w: u64) -> Option<usize> {
    let tag = w >> TAG_SHIFT;
    if tag < crate::value::T_STR {
        return None;
    }
    let p = (w & PTR_MASK) as usize;
    if !super::space::is_cell_start(p) {
        return None;
    }
    Some(p)
}
