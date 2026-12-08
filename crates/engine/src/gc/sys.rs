#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    const MEM_RESERVE: u32 = 0x2000;
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_READWRITE: u32 = 4;

    extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, prot: u32) -> *mut c_void;
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
        fn RtlCaptureContext(ctx: *mut c_void);
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetWriteWatch(flags: u32, base: *mut c_void, size: usize, addrs: *mut *mut c_void, count: *mut usize, gran: *mut u32) -> u32;
        fn ResetWriteWatch(base: *mut c_void, size: usize) -> u32;
    }

    #[repr(C, align(16))]
    pub struct Context([u8; 1232]);

    impl Context {
        pub const fn new() -> Context {
            Context([0; 1232])
        }
    }

    pub const SUPPORTED: bool = true;

    const MEM_WRITE_WATCH: u32 = 0x0020_0000;

    pub unsafe fn reserve_watch(size: usize) -> *mut u8 {
        VirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE | MEM_WRITE_WATCH, PAGE_READWRITE) as *mut u8
    }

    pub unsafe fn reset_watch(base: usize, size: usize) {
        ResetWriteWatch(base as *mut c_void, size);
    }

    pub unsafe fn dirty_pages(base: usize, size: usize, out: &mut dyn FnMut(usize)) -> bool {
        let mut addrs: [*mut c_void; 1024] = [std::ptr::null_mut(); 1024];
        let mut cur = base;
        let end = base + size;
        while cur < end {
            let mut n = 1024usize;
            let mut g = 0u32;
            if GetWriteWatch(0, cur as *mut c_void, end - cur, addrs.as_mut_ptr(), &mut n, &mut g) != 0 {
                return false;
            }
            for a in addrs.iter().take(n) {
                out(*a as usize);
            }
            if n < 1024 {
                break;
            }
            cur = addrs[n - 1] as usize + 4096;
        }
        true
    }

    pub unsafe fn reserve(size: usize) -> *mut u8 {
        VirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, PAGE_READWRITE) as *mut u8
    }

    pub unsafe fn commit(ptr: *mut u8, size: usize) -> bool {
        !VirtualAlloc(ptr as *mut c_void, size, MEM_COMMIT, PAGE_READWRITE).is_null()
    }

    pub unsafe fn stack_high() -> usize {
        let (mut low, mut high) = (0usize, 0usize);
        GetCurrentThreadStackLimits(&mut low, &mut high);
        high
    }

    #[inline(never)]
    pub unsafe fn capture(ctx: *mut Context) {
        RtlCaptureContext(ctx as *mut c_void);
    }

    pub unsafe fn static_ranges(out: &mut dyn FnMut(usize, usize)) {
        let base = GetModuleHandleW(std::ptr::null()) as usize;
        if base == 0 {
            return;
        }
        let nt = base + *((base + 0x3C) as *const u32) as usize;
        if *(nt as *const u32) != 0x0000_4550 {
            return;
        }
        let nsec = *((nt + 6) as *const u16) as usize;
        let opt_size = *((nt + 20) as *const u16) as usize;
        let sections = nt + 24 + opt_size;
        for i in 0..nsec {
            let s = sections + i * 40;
            let vsize = *((s + 8) as *const u32) as usize;
            let va = *((s + 12) as *const u32) as usize;
            let ch = *((s + 36) as *const u32);
            if ch & 0x8000_0000 != 0 && vsize != 0 {
                out(base + va, base + va + vsize);
            }
        }
    }

    pub unsafe fn teb_slots() -> (usize, usize) {
        let teb: usize;
        std::arch::asm!("mov {}, gs:[0x30]", out(reg) teb);
        (teb + 0x1480, teb + 0x1680)
    }

    pub unsafe fn tls_range() -> Option<(usize, usize)> {
        let base = GetModuleHandleW(std::ptr::null()) as usize;
        if base == 0 {
            return None;
        }
        let nt = base + *((base + 0x3C) as *const u32) as usize;
        let opt = nt + 24;
        let dir = opt + 112 + 9 * 8;
        let rva = *(dir as *const u32) as usize;
        if rva == 0 {
            return None;
        }
        let tls = base + rva;
        let start = *(tls as *const u64) as usize;
        let end = *((tls + 8) as *const u64) as usize;
        let idx_addr = *((tls + 16) as *const u64) as usize;
        let zero = *((tls + 32) as *const u32) as usize;
        let idx = *(idx_addr as *const u32) as usize;
        let tlsp: usize;
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) tlsp);
        if tlsp == 0 {
            return None;
        }
        let block = *((tlsp + idx * 8) as *const usize);
        if block == 0 {
            return None;
        }
        Some((block, block + (end - start) + zero))
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct Context;

    impl Context {
        pub const fn new() -> Context {
            Context
        }
    }

    pub const SUPPORTED: bool = false;

    pub unsafe fn reserve_watch(_size: usize) -> *mut u8 {
        std::ptr::null_mut()
    }

    pub unsafe fn reset_watch(_base: usize, _size: usize) {}

    pub unsafe fn dirty_pages(_base: usize, _size: usize, _out: &mut dyn FnMut(usize)) -> bool {
        false
    }

    pub unsafe fn reserve(_size: usize) -> *mut u8 {
        std::ptr::null_mut()
    }

    pub unsafe fn commit(_ptr: *mut u8, _size: usize) -> bool {
        false
    }

    pub unsafe fn stack_high() -> usize {
        0
    }

    pub unsafe fn capture(_ctx: *mut Context) {}

    pub unsafe fn static_ranges(_out: &mut dyn FnMut(usize, usize)) {}

    pub unsafe fn teb_slots() -> (usize, usize) {
        (0, 0)
    }

    pub unsafe fn tls_range() -> Option<(usize, usize)> {
        None
    }
}

pub use imp::*;
