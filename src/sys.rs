//! The system primitives the samplers share.
//!
//! `libc` marks its Mach bindings deprecated in favour of the `mach2` crate, but `mach2` lacks
//! `host_processor_info` and `host_statistics64`. Keeping the deprecated calls here, behind one
//! `allow`, is simpler than pulling in two binding crates.
#![allow(deprecated)]

use std::{ffi::CStr, mem::MaybeUninit, sync::OnceLock};

/// The Mach host port. `mach_host_self` adds a port reference on every call, so fetch it once.
pub fn host() -> libc::mach_port_t {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    // SAFETY: no preconditions; returns the caller's host port.
    *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
}

pub fn task() -> libc::mach_port_t {
    // SAFETY: `mach_task_self_` is set by the runtime before main and never changes.
    unsafe { libc::mach_task_self_ }
}

/// Time since the machine booted.
pub fn uptime() -> Option<std::time::Duration> {
    // SAFETY: `kern.boottime` is a struct timeval.
    let boot = unsafe { sysctl::<libc::timeval>(c"kern.boottime") }?;
    let boot = std::time::UNIX_EPOCH + std::time::Duration::from_secs(boot.tv_sec as u64);
    std::time::SystemTime::now().duration_since(boot).ok()
}

/// Reads a fixed-size `sysctl` value by name. `None` if the key is missing or the size differs.
///
/// # Safety
/// `T` must be the plain C type the kernel stores under `name`.
pub unsafe fn sysctl<T>(name: &CStr) -> Option<T> {
    let mut value = MaybeUninit::<T>::uninit();
    let mut len = size_of::<T>();
    // SAFETY: `value` has room for `len` bytes and both pointers outlive the call.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    // SAFETY: the kernel filled exactly `size_of::<T>()` bytes of a `T` (caller's contract).
    (status == 0 && len == size_of::<T>()).then(|| unsafe { value.assume_init() })
}
