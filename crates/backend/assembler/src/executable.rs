// Ported from JavaScriptCore jit/ExecutableAllocator.cpp, BSD-2-Clause, Copyright Apple Inc.

use std::ptr::NonNull;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    ReadWrite,
    ReadExecute,
}

pub struct ExecutableMemory {
    base: NonNull<u8>,
    size: usize,
    protection: Protection,
}

unsafe impl Send for ExecutableMemory {}
unsafe impl Sync for ExecutableMemory {}

pub fn page_size() -> usize {
    sys::page_size()
}

impl ExecutableMemory {
    pub fn allocate(size: usize) -> Option<ExecutableMemory> {
        let page = page_size();
        let size = (size.max(1) + page - 1) & !(page - 1);
        let base = sys::reserve_rw(size)?;
        Some(ExecutableMemory { base, size, protection: Protection::ReadWrite })
    }

    pub fn start(&self) -> *mut u8 {
        self.base.as_ptr()
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn protection(&self) -> Protection {
        self.protection
    }

    pub fn contains(&self, address: *const u8) -> bool {
        let a = address as usize;
        let b = self.base.as_ptr() as usize;
        a >= b && a < b + self.size
    }

    pub fn writable(&mut self) -> Option<&mut [u8]> {
        if self.protection != Protection::ReadWrite {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts_mut(self.base.as_ptr(), self.size) })
    }

    pub fn make_writable(&mut self) -> bool {
        if self.protection == Protection::ReadWrite {
            return true;
        }
        if sys::protect(self.base.as_ptr(), self.size, Protection::ReadWrite) {
            self.protection = Protection::ReadWrite;
            true
        } else {
            false
        }
    }

    pub fn make_executable(&mut self) -> bool {
        if sys::protect(self.base.as_ptr(), self.size, Protection::ReadExecute) {
            self.protection = Protection::ReadExecute;
            flush_instruction_cache(self.base.as_ptr(), self.size);
            true
        } else {
            false
        }
    }
}

impl Drop for ExecutableMemory {
    fn drop(&mut self) {
        sys::release(self.base.as_ptr(), self.size);
    }
}

pub fn flush_instruction_cache(start: *const u8, size: usize) {
    sys::flush(start, size);
}

pub unsafe fn perform_jit_memcpy(dst: *mut u8, src: *const u8, n: usize) {
    if n == 0 {
        return;
    }
    let page = page_size();
    let begin = (dst as usize) & !(page - 1);
    let end = (dst as usize + n + page - 1) & !(page - 1);
    let was_executable = sys::is_executable(begin as *const u8);
    if was_executable {
        sys::protect(begin as *mut u8, end - begin, Protection::ReadWrite);
    }
    std::ptr::copy_nonoverlapping(src, dst, n);
    if was_executable {
        sys::protect(begin as *mut u8, end - begin, Protection::ReadExecute);
    }
    flush_instruction_cache(dst, n);
}

#[cfg(windows)]
mod sys {
    use super::Protection;
    use std::ptr::NonNull;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_RELEASE,
        MEM_RESERVE, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    pub fn page_size() -> usize {
        unsafe {
            let mut info: SYSTEM_INFO = std::mem::zeroed();
            GetSystemInfo(&mut info);
            info.dwPageSize as usize
        }
    }

    pub fn reserve_rw(size: usize) -> Option<NonNull<u8>> {
        let p = unsafe { VirtualAlloc(std::ptr::null(), size, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        NonNull::new(p as *mut u8)
    }

    pub fn protect(p: *mut u8, size: usize, prot: Protection) -> bool {
        let flags = match prot {
            Protection::ReadWrite => PAGE_READWRITE,
            Protection::ReadExecute => PAGE_EXECUTE_READ,
        };
        let mut old = 0u32;
        unsafe { VirtualProtect(p as *const _, size, flags, &mut old) != 0 }
    }

    pub fn is_executable(p: *const u8) -> bool {
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQuery(p as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) == 0 {
                return false;
            }
            matches!(info.Protect, PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY)
        }
    }

    pub fn release(p: *mut u8, _size: usize) {
        unsafe {
            VirtualFree(p as *mut _, 0, MEM_RELEASE);
        }
    }

    pub fn flush(p: *const u8, size: usize) {
        unsafe {
            FlushInstructionCache(GetCurrentProcess(), p as *const _, size);
        }
    }
}

#[cfg(unix)]
mod sys {
    use super::Protection;
    use std::ptr::NonNull;

    pub fn page_size() -> usize {
        unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize }
    }

    pub fn reserve_rw(size: usize) -> Option<NonNull<u8>> {
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            None
        } else {
            NonNull::new(p as *mut u8)
        }
    }

    pub fn protect(p: *mut u8, size: usize, prot: Protection) -> bool {
        let flags = match prot {
            Protection::ReadWrite => libc::PROT_READ | libc::PROT_WRITE,
            Protection::ReadExecute => libc::PROT_READ | libc::PROT_EXEC,
        };
        unsafe { libc::mprotect(p as *mut _, size, flags) == 0 }
    }

    pub fn is_executable(_p: *const u8) -> bool {
        true
    }

    pub fn release(p: *mut u8, size: usize) {
        unsafe {
            libc::munmap(p as *mut _, size);
        }
    }

    #[cfg(target_arch = "aarch64")]
    pub fn flush(p: *const u8, size: usize) {
        extern "C" {
            fn __clear_cache(begin: *mut libc::c_char, end: *mut libc::c_char);
        }
        unsafe { __clear_cache(p as *mut _, p.add(size) as *mut _) }
    }

    #[cfg(not(target_arch = "aarch64"))]
    pub fn flush(_p: *const u8, _size: usize) {}
}
