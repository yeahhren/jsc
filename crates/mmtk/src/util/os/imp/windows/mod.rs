use crate::util::address::Address;
use crate::util::os::*;
use std::io::{Error, ErrorKind, Result};
use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT,
    MEM_DECOMMIT, MEM_FREE, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS,
    PAGE_PROTECTION_FLAGS, PAGE_READWRITE,
};

const GRANULE: usize = 64 << 10;

pub struct Windows;

impl MmapProtection {
    fn get_native_flags(&self) -> PAGE_PROTECTION_FLAGS {
        match self {
            Self::ReadWrite => PAGE_READWRITE,
            Self::ReadWriteExec => PAGE_EXECUTE_READWRITE,
            Self::NoAccess => PAGE_NOACCESS,
        }
    }
}

struct Region {
    base: usize,
    end: usize,
    state: u32,
}

fn query(addr: usize) -> Option<Region> {
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let n = unsafe {
        VirtualQuery(
            addr as *const _,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if n == 0 {
        return None;
    }
    let base = info.BaseAddress as usize;
    Some(Region {
        base,
        end: base + info.RegionSize,
        state: info.State,
    })
}

fn regions(start: usize, end: usize, mut f: impl FnMut(usize, usize, u32) -> Result<()>) -> Result<()> {
    let mut a = start;
    while a < end {
        let r = query(a).ok_or_else(Error::last_os_error)?;
        let b = r.end.min(end);
        f(a, b, r.state)?;
        a = b;
    }
    Ok(())
}

fn reserve_free(start: usize, end: usize) -> Result<()> {
    let lo = start & !(GRANULE - 1);
    let hi = (end + GRANULE - 1) & !(GRANULE - 1);
    regions(lo, hi, |a, b, state| {
        if state != MEM_FREE {
            return Ok(());
        }
        let a = (a + GRANULE - 1) & !(GRANULE - 1);
        let b = b & !(GRANULE - 1);
        if b > a {
            let p = unsafe { VirtualAlloc(a as *const _, b - a, MEM_RESERVE, PAGE_NOACCESS) };
            if p.is_null() {
                return Err(Error::last_os_error());
            }
        }
        Ok(())
    })
}

pub fn prefault(start: usize, len: usize) -> Result<()> {
    reserve_free(start, start + len)?;
    let p = unsafe { VirtualAlloc(start as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
    if p.is_null() {
        return Err(Error::last_os_error());
    }
    let mut a = start;
    while a < start + len {
        unsafe { std::ptr::read_volatile(a as *const u8) };
        a += 4096;
    }
    Ok(())
}

fn commit(start: usize, end: usize, prot: PAGE_PROTECTION_FLAGS) -> Result<()> {
    regions(start, end, |a, b, _| {
        let p = unsafe { VirtualAlloc(a as *const _, b - a, MEM_COMMIT, prot) };
        if p.is_null() {
            Err(Error::last_os_error())
        } else {
            Ok(())
        }
    })
}

fn decommit(start: usize, end: usize) -> Result<()> {
    regions(start, end, |a, b, state| {
        if state == MEM_COMMIT && unsafe { VirtualFree(a as *mut _, b - a, MEM_DECOMMIT) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    })
}

fn map_fixed(start: Address, size: usize, strategy: MmapStrategy, annotation: &MmapAnnotation<'_>) -> MmapResult<Address> {
    let (a, b) = (start.as_usize(), start.as_usize() + size);
    let fail = |e: Error| MmapError::new(start, size, annotation, e);
    if !strategy.replace {
        let mut taken = false;
        regions(a, b, |_, _, state| {
            if state == MEM_COMMIT || (!strategy.reserve && state == MEM_RESERVE) {
                taken = true;
            }
            Ok(())
        })
        .map_err(fail)?;
        if taken {
            return Err(fail(Error::from(ErrorKind::AlreadyExists)));
        }
    }
    reserve_free(a, b).map_err(fail)?;
    if strategy.reserve {
        commit(a, b, strategy.prot.get_native_flags()).map_err(fail)?;
    }
    Ok(start)
}

fn map_aligned(preferred: Address, size: usize, align: usize, strategy: MmapStrategy, annotation: &MmapAnnotation<'_>) -> MmapResult<Address> {
    let align = align.max(GRANULE);
    if !preferred.is_zero() && preferred.is_aligned_to(align) {
        let p = unsafe { VirtualAlloc(preferred.to_ptr(), size, MEM_RESERVE, PAGE_NOACCESS) };
        if !p.is_null() {
            let at = Address::from_mut_ptr(p);
            if strategy.reserve {
                commit(at.as_usize(), at.as_usize() + size, strategy.prot.get_native_flags())
                    .map_err(|e| MmapError::new(at, size, annotation, e))?;
            }
            return Ok(at);
        }
    }
    for _ in 0..16 {
        let probe = unsafe { VirtualAlloc(std::ptr::null(), size + align, MEM_RESERVE, PAGE_NOACCESS) };
        if probe.is_null() {
            return Err(MmapError::new(preferred, size, annotation, Error::last_os_error()));
        }
        let at = (probe as usize + align - 1) & !(align - 1);
        unsafe { VirtualFree(probe, 0, MEM_RELEASE) };
        let p = unsafe { VirtualAlloc(at as *const _, size, MEM_RESERVE, PAGE_NOACCESS) };
        if p.is_null() {
            continue;
        }
        if strategy.reserve {
            commit(at, at + size, strategy.prot.get_native_flags())
                .map_err(|e| MmapError::new(unsafe { Address::from_usize(at) }, size, annotation, e))?;
        }
        return Ok(unsafe { Address::from_usize(at) });
    }
    Err(MmapError::new(preferred, size, annotation, Error::from(ErrorKind::OutOfMemory)))
}

impl OSMemory for Windows {
    fn dzmmap(start: Address, size: usize, strategy: MmapStrategy, annotation: &MmapAnnotation<'_>) -> MmapResult<Address> {
        map_fixed(start, size, strategy, annotation)
    }

    fn dzmmap_anywhere(size: usize, align: usize, strategy: MmapStrategy, annotation: &MmapAnnotation<'_>) -> MmapResult<Address> {
        map_aligned(Address::ZERO, size, align, strategy, annotation)
    }

    fn dzmmap_preferred(start: Address, size: usize, align: usize, strategy: MmapStrategy, annotation: &MmapAnnotation<'_>) -> MmapResult<Address> {
        map_aligned(start, size, align, strategy, annotation)
    }

    fn munmap(start: Address, size: usize) -> Result<()> {
        decommit(start.as_usize(), start.as_usize() + size)
    }

    fn set_memory_access(start: Address, size: usize, prot: MmapProtection) -> Result<()> {
        let flags = prot.get_native_flags();
        regions(start.as_usize(), start.as_usize() + size, |a, b, state| {
            if state != MEM_COMMIT {
                return Ok(());
            }
            let mut old: PAGE_PROTECTION_FLAGS = 0;
            if unsafe { VirtualProtect(a as *const _, b - a, flags, &mut old) } == 0 {
                return Err(Error::last_os_error());
            }
            Ok(())
        })
    }

    fn is_mmap_oom(os_errno: i32) -> bool {
        os_errno == 8 || os_errno == 1455
    }

    fn panic_if_unmapped(start: Address, size: usize) {
        let _ = regions(start.as_usize(), start.as_usize() + size, |a, _, state| {
            if state != MEM_COMMIT {
                panic!("{} of size {} is not mapped", unsafe { Address::from_usize(a) }, size);
            }
            Ok(())
        });
    }
}

impl OSProcess for Windows {
    type ProcessIDType = u32;
    type ThreadIDType = u32;

    fn get_process_memory_maps() -> Result<String> {
        Ok(String::from("(process memory maps are not available on Windows)"))
    }

    fn get_process_id() -> Result<Self::ProcessIDType> {
        Ok(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessId() })
    }

    fn get_thread_id() -> Result<Self::ThreadIDType> {
        Ok(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() })
    }

    fn get_total_num_cpus() -> CoreNum {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as CoreNum
    }

    fn bind_current_thread_to_core(core_id: CoreId) {
        Self::bind_current_thread_to_cpuset(&[core_id])
    }

    fn bind_current_thread_to_cpuset(core_ids: &[CoreId]) {
        let mask = core_ids.iter().filter(|c| (**c as u32) < usize::BITS).fold(0usize, |m, c| m | (1usize << *c));
        unsafe {
            windows_sys::Win32::System::Threading::SetThreadAffinityMask(
                windows_sys::Win32::System::Threading::GetCurrentThread(),
                mask,
            )
        };
    }
}
