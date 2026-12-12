#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    extern "system" {
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
        fn RtlCaptureContext(ctx: *mut c_void);
    }

    #[repr(C, align(16))]
    pub struct Context([u8; 1232]);

    impl Context {
        pub const fn new() -> Context {
            Context([0; 1232])
        }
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

}

#[cfg(unix)]
mod imp {
    use std::ffi::c_void;

    const PROT_NONE: i32 = 0;
    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const MAP_PRIVATE: i32 = 2;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const MAP_ANON: i32 = 0x20;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const MAP_NORESERVE: i32 = 0x4000;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const MAP_ANON: i32 = 0x1000;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const MAP_NORESERVE: i32 = 0x40;
    const MAP_FAILED: usize = usize::MAX;

    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
        fn getpagesize() -> i32;
        fn pthread_self() -> usize;
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    extern "C" {
        fn pthread_getattr_np(thread: usize, attr: *mut c_void) -> i32;
        fn pthread_attr_getstack(attr: *const c_void, addr: *mut *mut c_void, size: *mut usize) -> i32;
        fn pthread_attr_destroy(attr: *mut c_void) -> i32;
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    extern "C" {
        fn pthread_get_stackaddr_np(thread: usize) -> *mut c_void;
    }

    #[repr(C, align(16))]
    pub struct Context([u64; 24]);

    impl Context {
        pub const fn new() -> Context {
            Context([0; 24])
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub unsafe fn stack_high() -> usize {
        let mut attr = [0u64; 32];
        let attr = attr.as_mut_ptr() as *mut c_void;
        if pthread_getattr_np(pthread_self(), attr) != 0 {
            return 0;
        }
        let mut addr: *mut c_void = std::ptr::null_mut();
        let mut size = 0usize;
        let ok = pthread_attr_getstack(attr, &mut addr, &mut size) == 0;
        pthread_attr_destroy(attr);
        if ok {
            addr as usize + size
        } else {
            0
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub unsafe fn stack_high() -> usize {
        pthread_get_stackaddr_np(pthread_self()) as usize
    }

    #[cfg(target_arch = "x86_64")]
    #[inline(never)]
    pub unsafe fn capture(ctx: *mut Context) {
        std::arch::asm!(
            "mov [{0}], rbx",
            "mov [{0} + 8], rbp",
            "mov [{0} + 16], r12",
            "mov [{0} + 24], r13",
            "mov [{0} + 32], r14",
            "mov [{0} + 40], r15",
            in(reg) ctx,
            options(nostack, preserves_flags)
        );
    }

    #[cfg(target_arch = "aarch64")]
    #[inline(never)]
    pub unsafe fn capture(ctx: *mut Context) {
        std::arch::asm!(
            "stp x19, x20, [{0}]",
            "stp x21, x22, [{0}, #16]",
            "stp x23, x24, [{0}, #32]",
            "stp x25, x26, [{0}, #48]",
            "stp x27, x28, [{0}, #64]",
            "stp x29, x30, [{0}, #80]",
            "stp d8, d9, [{0}, #96]",
            "stp d10, d11, [{0}, #112]",
            "stp d12, d13, [{0}, #128]",
            "stp d14, d15, [{0}, #144]",
            in(reg) ctx,
            options(nostack, preserves_flags)
        );
    }

    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[inline(never)]
    pub unsafe fn capture(_ctx: *mut Context) {}

}

#[cfg(not(any(windows, unix)))]
mod imp {
    pub struct Context;

    impl Context {
        pub const fn new() -> Context {
            Context
        }
    }

    pub const SUPPORTED: bool = false;

    pub unsafe fn stack_high() -> usize {
        0
    }

    pub unsafe fn capture(_ctx: *mut Context) {}

}

pub use imp::*;
