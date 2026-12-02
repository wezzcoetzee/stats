//! Memory, split the way Activity Monitor's Memory tab splits it.

use crate::sys;
use std::mem::MaybeUninit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

pub struct Memory {
    pub total: u64,
    /// Anonymous memory processes have allocated, minus what they marked purgeable.
    pub app: u64,
    /// Memory the kernel has pinned; it can't be compressed or paged out.
    pub wired: u64,
    /// Space the compressor uses to hold compressed pages.
    pub compressed: u64,
    pub swap_used: u64,
    pub pressure: Pressure,
}

impl Memory {
    /// Activity Monitor's "Memory Used".
    pub fn used(&self) -> u64 {
        self.app + self.wired + self.compressed
    }
}

pub fn sample() -> Option<Memory> {
    let mut stats = MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `stats` is a vm_statistics64 and `count` is its length in integers.
    let status = unsafe {
        libc::host_statistics64(
            sys::host(),
            libc::HOST_VM_INFO64,
            stats.as_mut_ptr().cast(),
            &mut count,
        )
    };
    if status != libc::KERN_SUCCESS {
        return None;
    }
    // SAFETY: the kernel filled the struct, and all-zero is a valid value for any field it skipped.
    let stats = unsafe { stats.assume_init() };

    // SAFETY: sysconf has no preconditions.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    let bytes = |pages: u32| u64::from(pages) * page_size;

    // SAFETY: each key holds the C type named here.
    let (total, swap, pressure) = unsafe {
        (
            sys::sysctl::<u64>(c"hw.memsize")?,
            sys::sysctl::<libc::xsw_usage>(c"vm.swapusage"),
            sys::sysctl::<i32>(c"kern.memorystatus_vm_pressure_level"),
        )
    };

    Some(Memory {
        total,
        app: bytes(
            stats
                .internal_page_count
                .saturating_sub(stats.purgeable_count),
        ),
        wired: bytes(stats.wire_count),
        compressed: bytes(stats.compressor_page_count),
        swap_used: swap.map_or(0, |s| s.xsu_used),
        // Values from <sys/kern_memorystatus.h>: 1 normal, 2 warn, 4 critical.
        pressure: match pressure {
            Some(4) => Pressure::Critical,
            Some(2) => Pressure::Warning,
            _ => Pressure::Normal,
        },
    })
}
